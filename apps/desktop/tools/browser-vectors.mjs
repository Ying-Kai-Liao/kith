// Runs a test page in a real Chromium: builds tools/<page> with Vite, serves it over loopback and reads the page's
// verdict. `npm run test:browser` runs the relay vectors (tools/browser-vectors, src/shared/relay-core/vectors.ts);
// `npm run test:browser -- browser-mermaid` the chat's diagrams. A request that leaves the loopback server or a console
// error (other than a CSP refusing a load, which is the page doing its job) fails the run. Needs Playwright's Chromium
// once:
//   npx playwright-core install chromium
import { createServer } from 'node:http'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { extname, join, resolve } from 'node:path'
import react from '@vitejs/plugin-react'
import { chromium } from 'playwright-core'
import { build } from 'vite'

const root = resolve(import.meta.dirname, process.argv[2] ?? 'browser-vectors')
const out = mkdtempSync(join(tmpdir(), 'kith-browser-vectors-'))
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.json': 'application/json', '.css': 'text/css' }

let server
let browser
let failed = false
try {
  await build({
    root, base: './', logLevel: 'warn', configFile: false,
    resolve: { alias: { '@shared': resolve(import.meta.dirname, '../src/shared') } },
    plugins: [react()],
    build: { outDir: out, emptyOutDir: true, target: 'es2022' },
  })
  server = createServer((req, res) => {
    const path = new URL(req.url, 'http://x').pathname
    try {
      const file = join(out, path === '/' ? 'index.html' : path.replace(/\.\.+/g, ''))
      res.writeHead(200, { 'content-type': TYPES[extname(file)] ?? 'application/octet-stream' })
      res.end(readFileSync(file))
    } catch {
      res.writeHead(404).end()
    }
  })
  await new Promise((r) => server.listen(0, '127.0.0.1', r))
  // The app's Chromium gives a sandboxed frame a process of its own (the chat's diagrams need that); Playwright's
  // headless shell only does when asked.
  browser = await chromium.launch({ args: ['--site-per-process', '--enable-features=IsolateSandboxedIframes'] })
  const page = await browser.newPage()
  const errors = []
  page.on('pageerror', (e) => errors.push(e.message))
  page.on('console', (m) => m.type() === 'error' && !m.text().includes('Content Security Policy') && errors.push(m.text()))
  const origin = `http://127.0.0.1:${server.address().port}`
  const outside = []
  await page.route('**/*', (route) => {
    const url = route.request().url()
    if (url.startsWith(`${origin}/`) || url.startsWith('data:')) return route.continue()
    outside.push(url)
    return route.abort()
  })
  await page.goto(`${origin}/`)
  // A page that never finished may be stuck in a loop, and asking it anything would wait for that.
  const done = await page.waitForFunction(() => window.__vectors?.done, null, { timeout: 30_000 }).then(() => true, () => false)
  const verdict = done ? await page.evaluate(() => window.__vectors) : undefined
  console.log(`browser: Chromium ${browser.version()}`)
  if (!verdict) {
    console.error('the page never finished', errors)
    failed = true
  } else {
    for (const r of verdict.results) console.log(`${r.ok ? 'ok  ' : 'FAIL'} ${r.name}${r.error ? ` (${r.error})` : ''}`)
    failed = verdict.results.some((r) => !r.ok) || verdict.results.length === 0
    console.log(`${verdict.results.filter((r) => r.ok).length}/${verdict.results.length} passed`)
  }
  for (const url of outside) console.error(`FAIL a request left the page: ${url}`)
  for (const e of errors) console.error(`FAIL console: ${e}`)
  failed ||= outside.length > 0 || errors.length > 0
} finally {
  await browser?.close()
  server?.close()
  rmSync(out, { recursive: true, force: true })
}
process.exit(failed ? 1 : 0)
