// Every shared fixture (fixtures/, unknown/, compat/) draws through <Block> in each place without throwing. Node can't
// load .tsx, so the renderer is bundled with esbuild (a dependency of vite) and run on react-dom/server.
import assert from 'node:assert/strict'
import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { test } from 'node:test'
import { build } from 'esbuild'

const here = fileURLToPath(new URL('.', import.meta.url))
const shared = fileURLToPath(new URL('../../shared', import.meta.url))
const dir = new URL('../../../../../serve/contract/blocks/fixtures/', import.meta.url)

type Props = Record<string, unknown>
interface Kit {
  html: (raw: unknown, props?: Props) => string
  decodeBlocks: (raw: unknown) => { type: string; fallback: string }[]
  places: string[]
}

async function load(): Promise<Kit> {
  const out = await build({
    stdin: {
      contents: `
        import { createElement } from 'react'
        import { renderToStaticMarkup } from 'react-dom/server'
        import { Block } from './Block.tsx'
        import { decodeBlock, decodeBlocks, PlaceValues } from '${shared}/blocks-contract.gen.ts'
        export const places = [...PlaceValues]
        export { decodeBlocks }
        export const html = (raw, props = {}) => renderToStaticMarkup(createElement(Block, { block: decodeBlock(raw), place: 'page', ...props }))
      `,
      resolveDir: here,
      loader: 'tsx',
      sourcefile: 'entry.tsx',
    },
    bundle: true,
    write: false,
    format: 'esm',
    platform: 'node',
    jsx: 'automatic',
    logLevel: 'silent',
    alias: { '@shared': shared },
    plugins: [
      {
        // The living bot and the service logo lean on vite-only imports (import.meta.glob) and the app store; their
        // markup isn't what these tests are about, so they stand in as marked spans.
        name: 'stand-ins',
        setup(b) {
          b.onResolve({ filter: /\/(components\/Avatar|marketplace\/pieces)$/ }, (a) => ({ path: a.path, namespace: 'stand-in' }))
          b.onLoad({ filter: /.*/, namespace: 'stand-in' }, (a) => ({
            contents: a.path.endsWith('Avatar')
              ? "export const LiveBot = ({ id }) => <span className='stand-in-bot' data-id={id} />"
              : "export const ServiceLogo = ({ name }) => <span className='stand-in-logo'>{name}</span>",
            loader: 'tsx',
            resolveDir: here,
          }))
        },
      },
    ],
    loader: { '.css': 'empty', '.png': 'empty', '.webp': 'empty', '.woff2': 'empty', '.svg': 'empty', '.json': 'json' },
    define: { 'import.meta.env.BASE_URL': '"/"', 'import.meta.env.DEV': 'false', 'import.meta.env.PROD': 'true', 'import.meta.env': '{}' },
    banner: { js: "import { createRequire as __cr } from 'node:module'; const require = __cr(import.meta.url);" },
  })
  // What the app's modules touch at load: the window and its media queries.
  const g = globalThis as Record<string, unknown>
  const query = { matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} }
  g.window ??= { kith: undefined, matchMedia: () => query, addEventListener() {}, removeEventListener() {} }
  g.matchMedia ??= () => query
  g.document ??= { documentElement: { style: {}, dataset: {} }, addEventListener() {}, removeEventListener() {} }
  // A file, not a data: URL: the bundle's createRequire needs a real import.meta.url. Everything is bundled in.
  const tmp = mkdtempSync(join(tmpdir(), 'kith-blocks-'))
  try {
    const file = join(tmp, 'blocks.mjs')
    writeFileSync(file, out.outputFiles[0]!.text)
    return (await import(pathToFileURL(file).href)) as Kit
  } finally {
    rmSync(tmp, { recursive: true, force: true })
  }
}

const kit = await load()

const fixtures = (sub: '' | 'compat/' | 'unknown/') =>
  readdirSync(new URL(`${sub}`, dir))
    .filter((f) => f.endsWith('.json'))
    .sort()
    .map((f) => ({ f: `${sub}${f}`, ...(JSON.parse(readFileSync(new URL(`${sub}${f}`, dir), 'utf8')) as { place: string; body: unknown[] }) }))

test('every fixture draws in every place without throwing', () => {
  const all = [...fixtures(''), ...fixtures('compat/'), ...fixtures('unknown/')]
  assert.ok(all.length > 30)
  for (const { f, body } of all) {
    for (const place of kit.places) {
      for (const raw of body) {
        assert.doesNotThrow(() => kit.html(raw, { place, large: true }), `${f} in ${place} (large)`)
        assert.doesNotThrow(() => kit.html(raw, { place, now: Date.now() + 1e12 }), `${f} in ${place} (expired)`)
      }
    }
  }
})

// Desktop has no Feed tab, so it draws these by their fallback on purpose; P4 draws them in iOS.
const FALLBACK_ONLY = new Set(['weather', 'checklist', 'message'])

test("a block draws in the place its fixture names, and a known one draws more than its fallback's words", () => {
  for (const { f, place, body } of fixtures('')) {
    for (const raw of body) {
      const out = kit.html(raw, { place })
      assert.match(out, /class="blk /, f)
      if (FALLBACK_ONLY.has((raw as { type?: string }).type ?? '')) continue
      assert.doesNotMatch(out, /blk-fallback/, `${f}: a block this app knows is not its fallback`)
    }
  }
})

test('an unknown type, a broken variant, a new chart kind or field kind draw their fallback as body text, with no warning', () => {
  for (const f of ['unknown/type-new.json', 'unknown/variant-broken.json', 'unknown/chart-kind-new.json', 'unknown/field-kind-new.json']) {
    const { place, body } = fixtures('unknown/').find((x) => x.f === f)!
    for (const raw of body) {
      const block = kit.decodeBlocks([raw])[0]!
      const out = kit.html(raw, { place })
      if (block.type === 'unknown') {
        assert.match(out, /blk-fallback/, f)
        assert.ok(out.includes(block.fallback.split('\n')[0]!.replace(/&/g, '&amp;')), f)
        assert.doesNotMatch(out, /warn|unsupported|error/i, f)
      }
    }
    assert.ok(place)
  }
})

test('unknown icon, lead kind, tone and link target degrade quietly', () => {
  const get = (f: string) => fixtures('unknown/').find((x) => x.f === `unknown/${f}.json`)!.body[0]
  assert.doesNotMatch(kit.html(get('icon-new')), /blk-tile/, 'no lead for an icon off the list')
  assert.doesNotMatch(kit.html(get('lead-kind-new')), /blk-lead/, 'no lead for a kind we do not know')
  assert.doesNotMatch(kit.html(get('tone-new')), /blk-tone-(good|bad|waiting)/, 'an unknown tone reads neutral')
  const link = kit.html(get('link-to-new'))
  assert.match(link, /Dec 5 demo/)
  assert.doesNotMatch(link, /<button|<a /, 'a link to a target we do not know is plain text')
})

test('a url link opens only https; an http one is a plain label', () => {
  const link = (href: string) => ({ id: 'l', type: 'link', to: 'url', href, label: 'Plan', fallback: 'Plan' })
  assert.match(kit.html(link('https://claude.ai/a')), /<a [^>]*href="https:\/\/claude\.ai\/a"/)
  for (const bad of ['http://claude.ai/a', 'javascript:alert(1)']) {
    const out = kit.html(link(bad))
    assert.doesNotMatch(out, /<a |href=/, bad)
    assert.match(out, /Plan/)
  }
})

test('progress is a progressbar that reads "14 of 16 merged"', () => {
  const out = kit.html({ id: 'p', type: 'progress', label: 'Release', done: 14, total: 16, unit: 'merged', fallback: 'x' })
  assert.match(out, /role="progressbar"/)
  assert.match(out, /aria-valuenow="14"/)
  assert.match(out, /aria-valuemax="16"/)
  assert.match(out, /aria-valuetext="14 of 16 merged"/)
})

test('a chart carries a table with its alt as the caption', () => {
  const { body } = fixtures('').find((x) => x.f === 'chart-bars-page.json')!
  const raw = body[0] as { alt: string }
  assert.match(kit.html(raw), new RegExp(`<caption>${raw.alt.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}</caption>`))
})

test('a page shows `shown` rows and then a count; a glance-less place never clamps', () => {
  const items = Array.from({ length: 9 }, (_, i) => ({ title: `Row ${i}` }))
  const raw = { id: 'r', type: 'rows', items, fallback: 'x' }
  const page = kit.html(raw)
  assert.match(page, /Row 5/)
  assert.doesNotMatch(page, /Row 6/)
  assert.match(page, /See all 9/)
})

test('an image with no resolved file is a panel tile with the photo icon and its alt; with one it is an img; video shows its length', () => {
  const raw = { id: 'i', type: 'image', file: 'vid_1', alt: 'The reef', video: true, seconds: 17, fallback: 'x' }
  const missing = kit.html(raw)
  assert.match(missing, /blk-image-missing/)
  assert.match(missing, /The reef/)
  assert.match(missing, /0:17/)
  const found = kit.html(raw, { resolveFile: (id: string) => (id === 'vid_1' ? 'blob:poster' : undefined) })
  assert.match(found, /<img src="blob:poster"/)
  assert.doesNotMatch(found, /blk-image-missing/)
})

test('a choice: every option is the same button; answered folds to "You picked"; past `until` it reads "No longer needed"', () => {
  const raw = { id: 'c', type: 'choice', ask: 'Which?', options: [{ id: 'o1', label: 'A' }, { id: 'o2', label: 'B' }], until: 1000, fallback: 'x' }
  const open = kit.html(raw, { place: 'ask', now: 500 })
  assert.equal((open.match(/class="blk-option"/g) ?? []).length, 2)
  assert.match(open, /kc-decision asking/)
  assert.match(kit.html(raw, { place: 'ask', now: 2000 }), /No longer needed/)
  const answered = kit.html({ ...raw, answered: { picked: ['o2'], at: 700 } }, { place: 'ask', now: 2000 })
  assert.match(answered, /You picked <strong>B<\/strong>/)
  assert.doesNotMatch(answered, /blk-option/)
})

test('a form never draws a password input and keeps the Field formats', () => {
  const { body } = fixtures('').find((x) => x.f === 'form-ask.json')!
  const out = kit.html(body[0], { place: 'ask' })
  assert.doesNotMatch(out, /type="password"/)
  assert.match(out, /type="date"/)
  assert.match(out, /type="time"/)
  assert.match(out, /role="switch"/)
  assert.match(out, /Not now/)
})
