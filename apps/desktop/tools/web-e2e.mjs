// Runs the built web client (npm run build:web output, built fresh into a temp folder here) in a real Chromium at phone
// width, served with the strict headers the hosting package will set (design §4.3), and checks:
//  - the join screen and the too-old-browser screen render at 375px with no horizontal scroll (screenshots saved),
//  - the invite shows who sent it and what it opens (made-up content, stubbed), the only cloud request being the
//    preview GET, without the token; "Get the app" copies the page link and goes to our download page,
//  - the invite leaves the address bar and is not sitting in IndexedDB in the clear,
//  - no Trusted Types or CSP violations, and no script loaded from anywhere but the page's own origin (Clerk included),
//  - a browser without Ed25519 makes no request to the cloud or Clerk at all.
// `npm run test:web`. Needs Playwright's Chromium once: npx playwright-core install chromium
// Screenshots go to $KITH_WEB_SHOTS (default: a temp folder) and the paths are printed.
import { createServer } from 'node:http'
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { extname, join, resolve } from 'node:path'
import { chromium } from 'playwright-core'
import { build } from 'vite'

const root = resolve(import.meta.dirname, '..')
const out = mkdtempSync(join(tmpdir(), 'kith-web-e2e-'))
const shots = process.env.KITH_WEB_SHOTS ?? mkdtempSync(join(tmpdir(), 'kith-web-shots-'))
mkdirSync(shots, { recursive: true })
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json', '.woff2': 'font/woff2', '.png': 'image/png', '.svg': 'image/svg+xml' }

const CLOUD = 'https://kith-cloud-dev.lykevin890919.workers.dev'
const CLERK = 'https://adjusted-starfish-4735.clerk.accounts.dev'
// Exactly what the page needs to connect to (reported in the PR): the cloud over https and wss, and Clerk's Frontend API.
const CSP = [
  "default-src 'none'",
  "script-src 'self'",
  "style-src 'self' 'unsafe-inline'",
  "img-src 'self' blob: data:",
  `connect-src ${CLOUD} ${CLOUD.replace('https:', 'wss:')} ${CLERK}`,
  "font-src 'self'",
  "manifest-src 'self'",
  "base-uri 'none'",
  "form-action 'none'",
  "frame-ancestors 'none'",
  "object-src 'none'",
  "require-trusted-types-for 'script'",
].join('; ')

const failures = []
const check = (ok, what) => {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`)
  if (!ok) failures.push(what)
}

/** Seals a preview as the owner's Mac does (contract InviteSealed). */
async function seal(token, computerId, inviteId, content) {
  const e = new TextEncoder()
  const ikm = await crypto.subtle.importKey('raw', e.encode(token), 'HKDF', false, ['deriveKey'])
  const key = await crypto.subtle.deriveKey({ name: 'HKDF', hash: 'SHA-256', salt: e.encode(inviteId), info: e.encode('kith invite preview v1') }, ikm, { name: 'AES-GCM', length: 256 }, false, ['encrypt'])
  const iv = crypto.getRandomValues(new Uint8Array(12))
  const ct = await crypto.subtle.encrypt({ name: 'AES-GCM', iv, additionalData: e.encode(`${computerId}/${inviteId}`) }, key, e.encode(JSON.stringify(content)))
  return { nonce: Buffer.from(iv).toString('base64'), ct: Buffer.from(ct).toString('base64') }
}

let server
let browser
try {
  process.chdir(root) // the config resolves its paths from the working directory
  await build({ configFile: resolve(root, 'vite.web.config.ts'), logLevel: 'warn', build: { outDir: out, emptyOutDir: true } })
  server = createServer((req, res) => {
    const path = new URL(req.url, 'http://x').pathname
    let file = join(out, path.replace(/\.\.+/g, ''))
    let body
    try {
      body = readFileSync(file)
    } catch {
      // The single-page fallback the Worker will have: /join and friends are the app.
      file = join(out, 'index.html')
      body = readFileSync(file)
    }
    res.writeHead(200, {
      'content-type': TYPES[extname(file)] ?? 'application/octet-stream',
      'content-security-policy': CSP,
      'x-content-type-options': 'nosniff',
      'referrer-policy': 'no-referrer',
    })
    res.end(body)
  })
  await new Promise((r) => server.listen(0, '127.0.0.1', r))
  const base = `http://127.0.0.1:${server.address().port}`
  browser = await chromium.launch()
  console.log(`browser: Chromium ${browser.version()}`)

  const TOKEN = 'SECRETTOKEN0123456789abcdef'
  const link = `${base}/join#c=cmp_demo&i=inv_demo&t=${TOKEN}`

  const PREVIEW_URL = `${CLOUD}/v1/invites/cmp_demo/inv_demo/preview`
  const sealed = await seal(TOKEN, 'cmp_demo', 'inv_demo', {
    v: 1,
    ownerName: 'Ada',
    computerName: '',
    note: 'Come and help with the household.',
    expiresAt: Date.now() + 86_400_000,
    items: [
      { kind: 'agent', name: 'Finance', level: 'ask', line: 'Answers questions about budgets and receipts' },
      { kind: 'group', name: 'Family', line: 'Finance, Planner' },
    ],
  })

  async function visit(name, { noEd25519 = false, answer = { state: 'live', preview: sealed }, colorScheme = 'light', height = 740 } = {}) {
    const context = await browser.newContext({ viewport: { width: 375, height }, deviceScaleFactor: 2, colorScheme })
    // Stubbed: no test talks to a real cloud. `answer: null` is a cloud that cannot be reached.
    await context.route(`${CLOUD}/**`, (route) =>
      answer ? route.fulfill({ status: 200, headers: { 'access-control-allow-origin': '*' }, contentType: 'application/json', body: JSON.stringify(answer) }) : route.abort(),
    )
    const page = await context.newPage()
    const violations = []
    const requests = []
    page.on('console', (m) => {
      const t = m.text()
      if (/Trusted ?Type|TrustedHTML|TrustedScript|Content Security Policy|violates the following/i.test(t)) violations.push(t)
    })
    page.on('pageerror', (e) => violations.push(`pageerror: ${e.message}`))
    page.on('request', (r) => requests.push({ url: r.url(), type: r.resourceType() }))
    if (noEd25519) {
      // A browser that lists WebCrypto but cannot do Ed25519: generateKey for it throws NotSupportedError.
      await page.addInitScript(() => {
        const original = SubtleCrypto.prototype.generateKey
        SubtleCrypto.prototype.generateKey = function (algorithm, ...rest) {
          if ((algorithm?.name ?? algorithm) === 'Ed25519') return Promise.reject(new DOMException('Unrecognized name.', 'NotSupportedError'))
          return original.call(this, algorithm, ...rest)
        }
      })
    }
    await page.goto(link)
    return { context, page, violations, requests, name }
  }

  // ---- 1. the join screen (a modern browser, signed out, with an invite link) ----
  {
    const v = await visit('join')
    await v.page.waitForSelector('[data-screen="sign-in"]', { timeout: 30_000 })
    await v.page.waitForTimeout(1500)
    await v.page.waitForSelector('[data-screen="invite-preview"][data-state="ready"]')
    const shot = join(shots, 'web-join-375.png')
    await v.page.screenshot({ path: shot, fullPage: true })
    console.log(`screenshot: ${shot}`)
    check(!(await v.page.url()).includes('#') && !(await v.page.url()).includes(TOKEN), 'the invite fragment is gone from the address bar')
    const scroll = await v.page.evaluate(() => ({ sw: document.documentElement.scrollWidth, iw: window.innerWidth }))
    check(scroll.sw <= scroll.iw, `no horizontal scroll at 375px (scrollWidth ${scroll.sw}, width ${scroll.iw})`)
    // What is really displayed: isVisible follows the CSS, not the hidden attribute.
    const providers = () => Promise.all(['Continue with Google', 'Continue with GitHub'].map((name) => v.page.getByRole('button', { name }).isVisible()))
    check((await providers()).every((shown) => !shown), 'an invited person sees no sign-in button before "Continue in browser"')
    await v.page.getByRole('button', { name: 'Continue in browser' }).click()
    check((await providers()).every(Boolean), 'and sees them after it')
    const text = await v.page.innerText('body')
    check(/invited/i.test(text) && /Google/.test(text) && /GitHub/.test(text), 'the join screen offers Google and GitHub for an invited person')
    const cloudRequests = v.requests.filter((r) => r.url.startsWith(CLOUD))
    check(cloudRequests.length === 1 && cloudRequests[0].url === PREVIEW_URL, `signed out, the only cloud request is the preview (${cloudRequests.map((r) => r.url).join(', ') || 'none'})`)
    check(!v.requests.some((r) => r.url.includes(TOKEN) && !r.url.startsWith(base)), 'and the token is not in it')
    check(/Ada invited you/.test(text) && /Come and help with the household/.test(text) && /Can ask/.test(text) && /Group/.test(text) && /Only join if you know Ada/.test(text), 'the invite shows who sent it, the note, the items and the trust line')
    const foreignScripts = v.requests.filter((r) => r.type === 'script' && !r.url.startsWith(base))
    check(foreignScripts.length === 0, `no script loaded from another origin (${foreignScripts.map((r) => r.url).join(', ') || 'none'})`)
    const origins = [...new Set(v.requests.map((r) => new URL(r.url).origin))]
    console.log(`origins the page contacted: ${origins.join(', ')}`)
    check(v.violations.length === 0, `no Trusted Types or CSP violations (${v.violations.join(' | ') || 'none'})`)
    // The token is sealed before sign-in: look through every IndexedDB record for it in the clear.
    const dump = await v.page.evaluate(async () => {
      const db = await new Promise((res, rej) => {
        const r = indexedDB.open('kith-web')
        r.onsuccess = () => res(r.result)
        r.onerror = () => rej(r.error)
      })
      const rows = {}
      for (const name of db.objectStoreNames) {
        rows[name] = await new Promise((res) => {
          const out = []
          const tx = db.transaction(name).objectStore(name).openCursor()
          tx.onsuccess = () => {
            const c = tx.result
            if (!c) return res(out)
            const val = c.value
            out.push({ key: c.key, bytes: val?.data ? Array.from(new Uint8Array(val.data)) : null, extractable: val?.privateKey?.extractable ?? null })
            c.continue()
          }
        })
      }
      return rows
    })
    const sealed = dump.invites?.find((r) => r.key === 'pending')
    check(!!sealed && sealed.bytes.length > 0, 'the waiting invite is stored in IndexedDB')
    check(sealed && !Buffer.from(sealed.bytes).includes(Buffer.from(TOKEN)), 'the invite token is not in IndexedDB in the clear')
    await v.context.close()
  }

  // ---- 1b. the other states: each still offers the sign-in ----
  for (const [name, answer, want, colorScheme] of [
    ['live', { state: 'live', preview: sealed }, /Ada invited you/, 'dark'],
    ['used', { state: 'used', preview: sealed }, /This invite was already used\. Ask for a new one\./, 'light'],
    ['used', { state: 'used', preview: sealed }, /sign in the same way/, 'dark'],
    ['expired', { state: 'expired', preview: null }, /This invite has expired\. Ask for a new one\./, 'light'],
    ['cancelled', { state: 'cancelled', preview: null }, /This invite was cancelled\. Ask for a new one\./, 'light'],
    ['no-preview', { state: 'live', preview: null }, /invited to a computer on Kith/, 'light'],
    ['unreachable', null, /invited to a computer on Kith/, 'dark'],
  ]) {
    const v = await visit(name, { answer, colorScheme })
    await v.page.waitForSelector('[data-screen="invite-preview"]:not([data-state="loading"])', { timeout: 30_000 })
    const shot = join(shots, `web-invite-${name}-${colorScheme}-375.png`)
    await v.page.screenshot({ path: shot, fullPage: true })
    console.log(`screenshot: ${shot}`)
    const text = await v.page.innerText('body')
    check(want.test(text), `${name} (${colorScheme}): ${want}`)
    await v.page.getByRole('button', { name: 'Continue in browser' }).click()
    check(await v.page.getByRole('button', { name: 'Continue with Google' }).isVisible(), `${name}: the sign-in buttons are offered`)
    await v.context.close()
  }

  // ---- 1c. "Get the app": the page link on the clipboard, then our download page ----
  {
    const v = await visit('get-app')
    await v.context.grantPermissions(['clipboard-read', 'clipboard-write'])
    await v.context.route('https://kithbot.app/**', (route) => route.fulfill({ status: 200, contentType: 'text/html', body: '<!doctype html><p>download</p>' }))
    await v.page.getByRole('link', { name: 'Get the app' }).click()
    await v.page.waitForURL('https://kithbot.app/download', { timeout: 10_000 })
    check(true, '"Get the app" opens https://kithbot.app/download')
    const copied = await v.page.evaluate(() => navigator.clipboard.readText())
    check(copied === `https://kithbot.app/i/cmp_demo/inv_demo#t=${TOKEN}`, `the page link was copied first (${copied.replace(TOKEN, '<token>')})`)
    await v.context.close()
  }

  // ---- 2. a browser without Ed25519: the too-old screen, and nothing sent anywhere ----
  {
    const v = await visit('too-old', { noEd25519: true })
    await v.page.waitForSelector('[data-screen="too-old"]', { timeout: 30_000 })
    const shot = join(shots, 'web-too-old-375.png')
    await v.page.screenshot({ path: shot })
    console.log(`screenshot: ${shot}`)
    const text = await v.page.innerText('body')
    check(/too old for Kith/i.test(text) && /Chrome, Safari or Firefox/.test(text), 'the too-old screen says what to do')
    const scroll = await v.page.evaluate(() => ({ sw: document.documentElement.scrollWidth, iw: window.innerWidth }))
    check(scroll.sw <= scroll.iw, `no horizontal scroll at 375px (scrollWidth ${scroll.sw}, width ${scroll.iw})`)
    const external = v.requests.filter((r) => !r.url.startsWith(base) && !r.url.startsWith('data:') && !r.url.startsWith('blob:'))
    check(external.length === 0, `a browser that fails the check contacts no one (${external.map((r) => r.url).join(', ') || 'none'})`)
    check(!(await v.page.url()).includes(TOKEN), 'and the invite is not kept in the address bar')
    const dump = await v.page.evaluate(async () => (await indexedDB.databases?.())?.map((d) => d.name) ?? [])
    check(!dump.includes('kith-web'), 'no IndexedDB database, so no key, is made')
    check(v.violations.length === 0, `no Trusted Types or CSP violations (${v.violations.join(' | ') || 'none'})`)
    await v.context.close()
  }

  // ---- 3. a laptop width still lays out ----
  {
    const context = await browser.newContext({ viewport: { width: 1280, height: 800 } })
    const page = await context.newPage()
    await page.goto(`${base}/`)
    await page.waitForSelector('[data-screen="sign-in"]', { timeout: 30_000 })
    for (const name of ['Continue with Google', 'Continue with GitHub'])
      check(await page.getByRole('button', { name }).isVisible(), `without an invite, "${name}" shows at once`)
    const shot = join(shots, 'web-signin-1280.png')
    await page.screenshot({ path: shot })
    console.log(`screenshot: ${shot}`)
    await context.close()
  }
} finally {
  await browser?.close()
  server?.close()
  rmSync(out, { recursive: true, force: true })
}
console.log(failures.length ? `${failures.length} check(s) failed` : 'all checks passed')
process.exit(failures.length ? 1 : 0)
