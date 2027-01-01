import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { beforeEach, test } from 'node:test'

registerHooks({ resolve(specifier, context, nextResolve) {
  if (specifier.startsWith('@shared/')) return nextResolve(new URL(`../../shared/${specifier.slice(8)}.ts`, import.meta.url).href, context)
  if (specifier.startsWith('.') && context.parentURL && !/\.[a-z]+$/.test(specifier)) {
    for (const ext of ['.ts', '.tsx']) {
      const url = new URL(`${specifier}${ext}`, context.parentURL)
      if (existsSync(url)) return nextResolve(url.href, context)
    }
  }
  return nextResolve(specifier, context)
} })

/** The main process: every request waits until the test answers it. */
interface Asked { what: string; answer(value: unknown): void }
let asked: Asked[] = []
const ask = (what: string) => new Promise<unknown>((answer) => asked.push({ what, answer }))
const take = (what: string) => {
  const at = asked.findIndex((a) => a.what === what)
  assert.notEqual(at, -1, `${what} was asked: ${asked.map((a) => a.what)}`)
  return asked.splice(at, 1)[0]
}
const settle = () => new Promise((r) => setTimeout(r, 0))

const session = (userId: string | null) => ({
  ready: true, configured: true, busy: false, error: null, cloudURL: null, appleSignIn: false, accounts: [], multiple: true,
  user: userId && { userId, email: null, avatarURL: null, photos: [] },
})
let onAccount: (s: unknown) => void = () => {}
Object.assign(globalThis, {
  localStorage: { getItem: () => null, setItem() {} },
  window: {
    addEventListener() {},
    kith: {
      platform: 'darwin',
      computerName: 'Mac',
      account: { state: async () => session(null), onChange: (f: typeof onAccount) => (onAccount = f) },
      cloud: { request: (method: string, path: string) => ask(`${method} ${path}`) },
      relay: { computers: () => ask('relay'), requestAccess: () => ask('access'), forget: async () => {}, restart: async () => {} },
      invites: { has: async () => false },
    },
  },
})

const { account } = await import('./account.ts')
const { CloudModel } = await import('./cloud.ts')
const { RelayMacs } = await import('./relay-macs.ts')
await account.start()

const signIn = async (user: string | null) => {
  onAccount(session(user))
  await settle()
}
const LIST = 'GET v1/computers'
const REGISTER = 'POST v1/devices'
const listed = (name: string) => ({ ok: true, value: { computers: [{ computerId: name, name, role: 'owner', online: true }] } })
const row = (name: string) => ({ computerId: name, name, signKey: `key-${name}`, role: 'member', access: 'none', online: true })
const relayed = (name: string) => ({ ok: true, value: [row(name)] })
const failed = (message: string) => ({ ok: false, error: { status: 403, code: 'forbidden', message } })

const errors: (string | null)[] = []
const app = { computers: [], local: null, subscribe() {}, store: () => null, detach() {}, setError: (m: string | null) => errors.push(m) } as never
// One of each for the window's life, as in the app: the account changes under them.
const cloud = new CloudModel(app)
const macs = new RelayMacs(app)

beforeEach(async () => {
  await signIn(null)
  asked = []
  errors.length = 0
})

const names = (m: { computers: { name: string }[] }) => m.computers.map((c) => c.name)

/** Signs in with this device registered, so the list is what is asked next. */
async function registered(user: string) {
  await signIn(user)
  take(REGISTER).answer({ ok: true, value: {} })
  await settle()
}

test("switching account clears the earlier account's computers at once", async () => {
  await registered('a')
  take(LIST).answer(listed('a-mac'))
  await settle()
  assert.deepEqual(names(cloud), ['a-mac'])
  await signIn('b')
  assert.deepEqual(names(cloud), [])
})

test('a list that arrives after the switch is not shown under the new account', async () => {
  await registered('a')
  const late = take(LIST)
  await registered('b')
  take(LIST).answer(listed('b-mac'))
  await settle()
  late.answer(listed('a-mac'))
  await settle()
  assert.deepEqual(names(cloud), ['b-mac'])
})

test("an earlier account's failure is not said to the new one, nor after signing out", async () => {
  await registered('a')
  const late = take(LIST)
  await signIn('b')
  late.answer(failed('not for a'))
  await settle()
  const register = take(REGISTER)
  await signIn(null)
  register.answer(failed('not for b'))
  await settle()
  assert.deepEqual(errors, [])
})

test('the relay list of an earlier account is dropped, its error too', async () => {
  await signIn('a')
  const [late, failing] = [take('relay'), (void macs.refresh(), take('relay'))]
  await signIn('b')
  take('relay').answer(relayed('b-mac'))
  await settle()
  late.answer(relayed('a-mac'))
  failing.answer(failed('not for a'))
  await settle()
  assert.deepEqual(names(macs), ['b-mac'])
  assert.equal(macs.error, null)
})

test("asking a Mac for access under an earlier account leaves the new one's ask alone", async () => {
  await signIn('a')
  take('relay').answer(relayed('shared-mac'))
  await settle()
  void macs.connect('shared-mac')
  await settle()
  const late = take('access')
  await signIn('b')
  take('relay').answer(relayed('shared-mac'))
  await settle()
  void macs.connect('shared-mac')
  await settle()
  late.answer(failed('not for a'))
  await settle()
  assert.deepEqual(macs.access.get('shared-mac'), { kind: 'asking' })
})
