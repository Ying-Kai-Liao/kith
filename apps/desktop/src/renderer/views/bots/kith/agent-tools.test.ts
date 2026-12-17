// The agent Details panel's Connections and Skills sections draw every state from plain data: loading, an agent
// with connectors and skills of each kind, none, a half that could not be read, and nothing at all. Node can't load
// .tsx, so the view is bundled with esbuild (a dependency of vite) and run on react-dom/server.
import assert from 'node:assert/strict'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { test } from 'node:test'
import { build } from 'esbuild'
import { parseTools, type KithTools } from '../../../../shared/kith-tools.ts'

const here = fileURLToPath(new URL('.', import.meta.url))
const shared = fileURLToPath(new URL('../../../../shared', import.meta.url))

type Props = Parameters<typeof import('./AgentToolsView.tsx').AgentToolsView>[0]
let render: (props: Partial<Props>) => string

test.before(async () => {
  const out = await build({
    stdin: {
      contents: `
        import { createElement } from 'react'
        import { renderToStaticMarkup } from 'react-dom/server'
        import { AgentToolsView } from './AgentToolsView.tsx'
        const noop = () => {}
        export const html = (props) => renderToStaticMarkup(createElement(AgentToolsView, { agentName: 'Designer', tools: null, error: null, busy: null, confirming: null, connecting: null, failedConnect: null, expanded: new Set(), installed: new Map([['linear', { id: 'linear', name: 'linear', description: '', kind: 'local', keys: [], registryName: 'app.linear/mcp' }]]), retry: noop, ask: noop, cancel: noop, removeConnector: noop, removeSkill: noop, connect: noop, cancelConnect: noop, addKey: noop, addConnection: noop, expand: noop, ...props }))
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
        // Icons read the symbol manifest through useSyncExternalStore, which has no server snapshot; a marked span stands in.
        name: 'icon-stand-in',
        setup(b) {
          b.onResolve({ filter: /(^|\/)Icon$/ }, (a) => ({ path: a.path, namespace: 'stand-in' }))
          b.onLoad({ filter: /.*/, namespace: 'stand-in' }, () => ({ contents: "export const Icon = ({ name }) => <span className='icon' data-name={name} />", loader: 'tsx', resolveDir: here }))
        },
      },
    ],
    loader: { '.css': 'empty', '.png': 'empty', '.webp': 'empty', '.woff2': 'empty', '.svg': 'empty', '.json': 'json' },
    define: { 'import.meta.env.BASE_URL': '"/"', 'import.meta.env.DEV': 'false', 'import.meta.env.PROD': 'true', 'import.meta.env': '{}' },
    banner: { js: "import { createRequire as __cr } from 'node:module'; const require = __cr(import.meta.url);" },
  })
  const g = globalThis as Record<string, unknown>
  const query = { matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} }
  g.window ??= { kith: undefined, matchMedia: () => query, addEventListener() {}, removeEventListener() {} }
  g.matchMedia ??= () => query
  g.document ??= { documentElement: { style: {}, dataset: {} }, addEventListener() {}, removeEventListener() {} }
  const tmp = mkdtempSync(join(tmpdir(), 'kith-agent-tools-'))
  try {
    const file = join(tmp, 'view.mjs')
    writeFileSync(file, out.outputFiles[0]!.text)
    const mod = (await import(pathToFileURL(file).href)) as { html: (p: Partial<Props>) => string }
    render = mod.html
  } finally {
    rmSync(tmp, { recursive: true, force: true })
  }
})

// What `kith <agent> connectors --json` and `skills --json` print, as the host passes them on.
const tools: KithTools = parseTools({
  connectors: [
    { name: 'figma', description: 'Frames and comments', profile: 'figma/studio', declared: true, status: 'ok', missing: [] },
    { name: 'notion', description: 'Notion API', profile: 'notion/library', declared: false, status: 'signed out', missing: [] },
    { name: 'linear', description: 'Issues', profile: 'linear/work', declared: false, status: 'missing secrets', missing: ['API_KEY'] },
    { name: 'stripe', description: 'Dashboard', profile: 'stripe/old', declared: false, status: 'unknown service', missing: [] },
    { name: 'slack', description: 'Chat', profile: null, declared: false, status: 'not granted', missing: [] },
  ],
  skills: [
    { name: 'critique', kind: 'own', description: 'Review a screen' },
    { name: 'type-scale', kind: 'learned', description: 'The scale it settled on' },
    { name: 'frontend-design', kind: 'linked', description: 'Frontend interfaces' },
  ],
})

const count = (html: string, needle: string) => html.split(needle).length - 1
const names = (html: string) => [...html.matchAll(/<strong[^>]*>([^<]+)<\/strong>/g)].map((m) => m[1])

test('Connections and Skills are two sections, Connections first, one row per state', () => {
  const html = render({ tools })
  assert.ok(html.indexOf('>Connections<') < html.indexOf('>Skills<'))
  assert.doesNotMatch(html, /Connectors and skills/)
  for (const name of ['figma', 'notion', 'linear', 'stripe', 'slack', 'critique', 'type-scale', 'frontend-design']) assert.match(html, new RegExp(`<strong[^>]*>${name}</strong>`))
  assert.match(html, /<p[^>]*>Frames and comments<\/p>/)
  assert.match(html, /<p[^>]*>Designer asks for it<\/p>/)
  assert.match(html, /<p[^>]*>Sign in to use it<\/p>/)
  assert.match(html, /<p[^>]*title="Needs API_KEY">Needs a key<\/p>/)
  assert.match(html, /<p[^>]*>Not on this Mac any more<\/p>/)
  assert.match(html, /Its own · Review a screen/)
  assert.match(html, /Learned · The scale it settled on/)
  assert.match(html, /From GitHub · Frontend interfaces/)
})

test('problem rows come first, connected ones after', () => {
  assert.deepEqual(names(render({ tools })).slice(0, 5), ['notion', 'linear', 'stripe', 'slack', 'figma'])
})

test('each state has its one control: Connect, Reconnect, Add key, or none', () => {
  const html = render({ tools })
  assert.equal(count(html, '>Connect<'), 1)
  assert.equal(count(html, '>Reconnect<'), 1)
  assert.equal(count(html, '>Add key<'), 1)
  // A key with no form to open shows the line only.
  assert.equal(count(render({ tools, installed: new Map() }), '>Add key<'), 0)
})

test('Add a connection is the last row of Connections, before Skills', () => {
  const html = render({ tools })
  const add = html.indexOf('Add a connection')
  assert.ok(add > html.indexOf('<strong class="kith-ellipsis">figma') && add < html.indexOf('>Skills<'))
  assert.match(html, /From the ones installed/)
})

test('only a connection that is not Not connected, and a linked skill, can be removed', () => {
  const html = render({ tools })
  for (const name of ['figma', 'notion', 'linear', 'stripe', 'frontend-design']) assert.match(html, new RegExp(`title="Remove ${name}"`))
  for (const name of ['critique', 'type-scale', 'slack']) assert.doesNotMatch(html, new RegExp(`title="Remove ${name}"`))
  assert.doesNotMatch(html, /kith-item/)
  assert.doesNotMatch(html, /class="kith-tool[^"]*"[^>]*style=/)
})

test('six rows then See all, in each section', () => {
  const many = parseTools({
    connectors: Array.from({ length: 8 }, (_, i) => ({ name: `svc${i}`, profile: `svc${i}/p`, status: 'ok' })),
    skills: Array.from({ length: 8 }, (_, i) => ({ name: `sk${i}`, kind: 'linked' })),
  })
  const html = render({ tools: many })
  assert.equal(count(html, 'See all 8'), 2)
  assert.equal(names(html).filter((n) => n.startsWith('svc')).length, 6)
  assert.equal(names(html).filter((n) => n.startsWith('sk')).length, 6)
  const all = render({ tools: many, expanded: new Set(['connections', 'skills']) })
  assert.equal(count(all, 'See all'), 0)
  assert.equal(names(all).filter((n) => n.startsWith('svc')).length, 8)
})

test('connecting shows the wait and a quiet Cancel, with no pill', () => {
  const html = render({ tools, connecting: 'c:notion:notion/library' })
  assert.match(html, /Finish signing in in the browser\./)
  assert.match(html, />Cancel</)
  assert.doesNotMatch(html, />Reconnect</)
  assert.doesNotMatch(html, /title="Remove notion"/)
})

test('a failed connect says nothing changed and offers Try again', () => {
  const html = render({ tools, failedConnect: 'c:notion:notion/library' })
  assert.match(html, /Couldn&#x27;t connect notion\. Nothing changed\./)
  assert.match(html, />Try again</)
})

test('one service under two logins is two rows with their own keys', () => {
  const two = parseTools({ connectors: [
    { name: 'github', profile: 'github/work', status: 'ok' },
    { name: 'github', profile: 'github/home', status: 'signed out' },
  ] })
  assert.equal(names(render({ tools: two })).filter((n) => n === 'github').length, 2)
})

test('reading shows a status line until the answer comes', () => {
  const html = render({})
  assert.match(html, /role="status"/)
  assert.match(html, /Reading/)
})

test('an agent with no connections and no skills says so and still offers Add a connection', () => {
  const html = render({ tools: parseTools({ connectors: [], skills: [] }) })
  assert.match(html, /No connections yet\./)
  assert.match(html, /No skills yet\./)
  assert.match(html, /Add a connection/)
})

test('a half that could not be read says why, and the other half still draws', () => {
  const html = render({ tools: parseTools({ connectors: [], skills: [{ name: 'critique', kind: 'own' }], connectorsError: '`kith x connectors --json` didn\'t print JSON' }) })
  assert.match(html, /<p[^>]*>Couldn&#x27;t load connections\.<\/p>/)
  assert.doesNotMatch(html, /--json[^"]*<\/p>/)
  assert.match(html, />Retry</)
  assert.match(html, /<strong[^>]*>critique<\/strong>/)
  assert.doesNotMatch(html, /No connections yet/)
})

test('both halves unreadable is two errors and one Retry', () => {
  const html = render({ tools: parseTools({ connectorsError: 'a', skillsError: 'b' }) })
  assert.match(html, /Couldn&#x27;t load connections\./)
  assert.match(html, /Couldn&#x27;t load skills\./)
  assert.equal(count(html, '>Retry<'), 1)
})

test('a host that does not answer says so plainly with Retry, not the loading line or the host\'s words', () => {
  const html = render({ error: 'timed out after 90 s' })
  assert.match(html, /Couldn&#x27;t load connections\./)
  assert.doesNotMatch(html, /<p[^>]*>[^<]*timed out/)
  assert.match(html, />Retry</)
  assert.doesNotMatch(html, /Reading/)
})

test('Remove asks first with the agent\'s name: the asked row shows Cancel and Remove, the others keep the trash', () => {
  const html = render({ tools, confirming: 'c:figma:figma/studio' })
  assert.match(html, /role="group" aria-label="Remove figma\?"/)
  assert.match(html, /Takes figma off Designer\. Its package still asks for it\./)
  assert.doesNotMatch(html, /title="Remove figma"/)
  assert.match(html, /title="Remove notion"/)
  const skill = render({ tools, confirming: 's:frontend-design' })
  assert.match(skill, /Takes frontend-design off Designer\./)
  assert.doesNotMatch(skill, /Its package still asks/)
})

test('a change in flight shows a spinner on that row only', () => {
  const html = render({ tools, busy: 'c:notion:notion/library' })
  assert.doesNotMatch(html, /title="Remove notion"/)
  assert.match(html, /title="Remove figma"/)
})

test('a failed Remove keeps the list and says why, with no Retry', () => {
  const html = render({ tools, error: 'Notion is part of the agent\'s package' })
  assert.match(html, /part of the agent&#x27;s package/)
  assert.doesNotMatch(html, />Retry</)
  assert.match(html, /<strong[^>]*>figma<\/strong>/)
})

test('no pronouns for people in the page text', () => {
  const html = render({ tools, connecting: 'c:notion:notion/library', failedConnect: 'c:linear:linear/work', confirming: 'c:figma:figma/studio' }).replace(/<[^>]*>/g, ' ')
  assert.doesNotMatch(html, /\b(you|your|he|she|his|her)\b/i)
})
