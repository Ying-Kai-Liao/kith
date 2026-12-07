import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'

registerHooks({ resolve(specifier, context, nextResolve) {
  if (specifier.startsWith('@shared/')) return nextResolve(new URL(`../../shared/${specifier.slice(8)}.ts`, import.meta.url).href, context)
  if (specifier.startsWith('.') && context.parentURL && !/\.[a-z]+$/.test(specifier)) {
    const url = new URL(`${specifier}.ts`, context.parentURL)
    if (existsSync(url)) return nextResolve(url.href, context)
  }
  return nextResolve(specifier, context)
} })

const { keyRows, onePasswordLine, fromOnePassword, keychainKeys, keychainLine, onePasswordKeys } = await import('../../shared/keys-rows.ts')
const { KeysStore } = await import('./keys-store.ts')
type HostClient = import('../client/host-client').HostClient

const key = (service: string, account: string, agents: string[]) => ({ profile: `${service}/${account}`, service, account, owner: null, vars: [], agents, lastUsed: null })

test('rows: signed out first, names spelled properly, subtitle = holders', () => {
  const rows = keyRows(
    [key('github', 'work', ['coder', 'designer']), key('stripe', 'team', [])],
    [
      { id: 'notion', name: 'Notion', kind: 'remote', keys: [], auth: 'signedOut' },
      { id: 'linear', name: 'Linear', kind: 'remote', keys: ['TOKEN'], auth: 'signedIn' },
      { id: 'composio-x', name: 'App', kind: 'composio', keys: [], auth: null },
      { id: 'plain', name: 'Plain', kind: 'local', keys: [] },
    ],
    [{ name: 'linear', connected: ['coder'] }],
    (a) => (a === 'coder' ? 'Coder' : a),
  )
  assert.deepEqual(rows.map((r) => [r.title, r.subtitle, r.signedOut]), [
    ['Notion', 'Signed out', true],
    ['GitHub', 'Coder, designer', false],
    ['Linear', 'Coder', false],
    ['Stripe', 'Not in use', false],
  ])
  assert.equal(rows[1].site, 'github.com')
})

test('rows: several accounts list the accounts; holders unread shows Connector', () => {
  const rows = keyRows([key('github', 'work', ['a']), key('github', 'home', [])], [{ id: 'x', name: 'X', kind: 'local', keys: ['K'] }], null)
  assert.equal(rows.find((r) => r.title === 'GitHub')?.subtitle, 'home, work')
  assert.equal(rows.find((r) => r.title === 'X')?.subtitle, 'Connector')
  assert.deepEqual(keyRows([], [], null), [])
})

test('1Password line counts the keys that come from it', () => {
  const c = [{ id: 'a', name: 'A', kind: 'local', keys: ['K'], keyStatus: [{ name: 'K', set: true, op: true }, { name: 'L', set: true, op: false }] }]
  assert.equal(fromOnePassword(c), 1)
  assert.equal(onePasswordLine(true, 1), 'Connected · 1 key comes from it')
  assert.equal(onePasswordLine(true, 3), 'Connected · 3 keys come from it')
  assert.equal(onePasswordLine(true, 0), 'Connected')
  assert.equal(onePasswordLine(false, 0), 'Not connected')
  assert.equal(onePasswordLine(null, 0), '')
})

test('Keychain lists kith-auth keys and set non-op connector keys, never Composio or 1Password ones', () => {
  const c = [
    { id: 'a', name: 'A', kind: 'local', keys: [], keyStatus: [{ name: 'K', set: true, op: true }, { name: 'L', set: true, op: false }, { name: 'M', set: false, op: false }], auth: 'signedOut' },
    { id: 'z', name: 'Z', kind: 'composio', keys: ['X'] },
  ]
  const list = keychainKeys([key('github', 'work', [])], c)
  assert.deepEqual(list.map((k) => [k.id, k.title, k.subtitle]), [['connector:a', 'A', 'L'], ['service:github', 'GitHub', 'work']])
  assert.deepEqual(onePasswordKeys(c).map((k) => [k.connector, k.key]), [['A', 'K']])
  assert.equal(keychainLine(0), 'On this Mac · No keys yet')
  assert.equal(keychainLine(1), 'On this Mac · 1 key')
  assert.equal(keychainLine(2), 'On this Mac · 2 keys')
  assert.equal(keychainLine(null), 'On this Mac')
})

test('load reads keys, connectors, holders and 1Password; a failing optional read keeps the rest', async () => {
  const client = {
    listKeys: async () => [key('github', 'work', ['coder'])],
    kithConnectorsAvailable: async () => { throw new Error('old host') },
    call: async (method: string) => {
      if (method === 'connectors') return { items: [{ id: 'n', name: 'N', kind: 'remote', keys: [], auth: 'signedOut' }] }
      return { onePasswordConnected: true }
    },
  } as unknown as HostClient
  const store = new KeysStore(async () => client)
  await store.load()
  assert.equal(store.loaded, true)
  assert.equal(store.keys.length, 1)
  assert.equal(store.connectors[0].id, 'n')
  assert.equal(store.available, null)
  assert.equal(store.onePassword, true)
})

test('delete sends an empty value once, even when clicked twice, then reads again', async () => {
  const calls: unknown[] = []
  let lists = 0
  let release = () => {}
  const gate = new Promise<void>((r) => (release = r))
  const client = {
    listKeys: async () => (lists++, []),
    kithConnectorsAvailable: async () => [],
    call: async (method: string, params: unknown) => {
      if (method === 'credentialUpdateConnector') { calls.push(params); await gate; return {} }
      return method === 'connectors' ? { items: [] } : { onePasswordConnected: false }
    },
  } as unknown as HostClient
  const store = new KeysStore(async () => client)
  const first = store.clear('n', 'TOKEN')
  const second = store.clear('n', 'TOKEN')
  await new Promise((r) => setTimeout(r, 0))
  assert.equal(store.busy.has('n:TOKEN'), true)
  release()
  await Promise.all([first, second])
  assert.deepEqual(calls, [{ id: 'n', fields: { TOKEN: '' } }])
  assert.equal(lists, 1)
  assert.equal(store.busy.size, 0)
})

test('a failed change shows its error and still frees the row', async () => {
  const client = { revokeKey: async () => { throw new Error('no') } } as unknown as HostClient
  const store = new KeysStore(async () => client)
  await store.remove('coder', key('github', 'work', ['coder']))
  assert.equal(store.changeError, 'no')
  assert.equal(store.busy.size, 0)
})
