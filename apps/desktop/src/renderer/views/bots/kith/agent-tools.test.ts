// The agent Details panel's "Connectors and skills" section draws every state from plain data: loading, an agent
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
        export const html = (props) => renderToStaticMarkup(createElement(AgentToolsView, { tools: null, error: null, busy: null, confirming: null, retry: noop, ask: noop, cancel: noop, removeConnector: noop, removeSkill: noop, ...props }))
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

test('connectors and skills draw as rows with the words for each state', () => {
  const html = render({ tools })
  assert.match(html, /Connectors and skills/)
  for (const name of ['figma', 'notion', 'linear', 'stripe', 'critique', 'type-scale', 'frontend-design']) assert.match(html, new RegExp(`<strong[^>]*>${name}</strong>`))
  // A ready connector says what it is; one with a problem says one of the iPhone's words, with the detail in the tooltip.
  assert.match(html, /<p[^>]*>Frames and comments<\/p>/)
  assert.match(html, /<p[^>]*title="Sign in to use it">Signed out<\/p>/)
  assert.match(html, /<p[^>]*title="Needs API_KEY">Needs a key<\/p>/)
  assert.match(html, /<p[^>]*title="Not installed on this Mac any more">Gone<\/p>/)
  assert.doesNotMatch(html, />Needs API_KEY</)
  assert.match(html, /Its own · Review a screen/)
  assert.match(html, /Learned · The scale it settled on/)
  assert.match(html, /From GitHub · Frontend interfaces/)
})

test('a connector the agent is not granted stays off the list', () => {
  assert.doesNotMatch(render({ tools }), /slack/)
})

test('only a connector and a linked skill can be removed, and each row is a row, not the column of a kith-item', () => {
  const html = render({ tools })
  for (const name of ['figma', 'notion', 'linear', 'stripe', 'frontend-design']) assert.match(html, new RegExp(`title="Remove ${name}"`))
  for (const name of ['critique', 'type-scale']) assert.doesNotMatch(html, new RegExp(`title="Remove ${name}"`))
  assert.equal(count(html, 'class="kith-tool"'), 7)
  assert.doesNotMatch(html, /kith-item/)
  // The old rows set display:flex inline on a column-flex class, which stacked Remove under the text.
  assert.doesNotMatch(html, /class="kith-tool[^"]*"[^>]*style=/)
})

test('a change in flight shows a spinner on that row only', () => {
  const html = render({ tools, busy: 'c:notion:notion/library' })
  assert.doesNotMatch(html, /title="Remove notion"/)
  assert.match(html, /title="Remove figma"/)
})

test('one service under two logins is two rows with their own keys', () => {
  const two = parseTools({ connectors: [
    { name: 'github', profile: 'github/work', status: 'ok' },
    { name: 'github', profile: 'github/home', status: 'signed out' },
  ] })
  const html = render({ tools: two })
  assert.equal(count(html, '<strong'), 2)
})

test('reading shows a status line until the answer comes', () => {
  const html = render({})
  assert.match(html, /role="status"/)
  assert.match(html, /Reading/)
})

test('an agent with neither connectors nor skills says so', () => {
  assert.match(render({ tools: parseTools({ connectors: [], skills: [] }) }), /None yet\. Add some from Extensions\./)
  // Only a connector it is not granted is as good as none.
  assert.match(render({ tools: parseTools({ connectors: [{ name: 'slack', status: 'not granted' }], skills: [] }) }), /None yet/)
})

test('a half that could not be read says why, and the other half still draws', () => {
  const html = render({ tools: parseTools({ connectors: [], skills: [{ name: 'critique', kind: 'own' }], connectorsError: '`kith x connectors --json` didn\'t print JSON' }) })
  // The page says it failed and offers Retry; kith's own sentence is the tooltip, not the line.
  assert.match(html, /<p[^>]*>Couldn&#x27;t load connectors\.<\/p>/)
  assert.doesNotMatch(html, /--json[^"]*<\/p>/)
  assert.match(html, />Retry</)
  assert.match(html, /<strong[^>]*>critique<\/strong>/)
  assert.doesNotMatch(html, /None yet/)
})

test('both halves unreadable is two errors and no empty line', () => {
  const html = render({ tools: parseTools({ connectorsError: 'a', skillsError: 'b' }) })
  assert.match(html, /Couldn&#x27;t load connectors\./)
  assert.match(html, /Couldn&#x27;t load skills\./)
  assert.equal(count(html, '>Retry<'), 1)
  assert.doesNotMatch(html, /None yet/)
})

test('a host that does not answer says so plainly with Retry, not the loading line or the host\'s words', () => {
  const html = render({ error: 'timed out after 90 s' })
  assert.match(html, /Couldn&#x27;t load connectors and skills\./)
  assert.doesNotMatch(html, /<p[^>]*>[^<]*timed out/)
  assert.match(html, />Retry</)
  assert.doesNotMatch(html, /Reading/)
})

test('Remove asks first: the asked row shows Cancel and Remove and what it does, the others keep the trash', () => {
  const html = render({ tools, confirming: 'c:figma:figma/studio' })
  assert.match(html, /role="group" aria-label="Remove figma\?"/)
  assert.match(html, />Cancel</)
  assert.match(html, /Takes figma off this agent\. Its package still asks for it\./)
  assert.doesNotMatch(html, /title="Remove figma"/)
  assert.match(html, /title="Remove notion"/)
  const skill = render({ tools, confirming: 's:frontend-design' })
  assert.match(skill, /Takes frontend-design off this agent\./)
  assert.doesNotMatch(skill, /Its package still asks/)
})

test('a failed Remove keeps the list and says why, with no Retry', () => {
  const html = render({ tools, error: 'Notion is part of the agent\'s package' })
  assert.match(html, /part of the agent&#x27;s package/)
  assert.doesNotMatch(html, />Retry</)
  assert.match(html, /<strong[^>]*>figma<\/strong>/)
})
