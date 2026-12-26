import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'
import type { Entry } from '../../shared/models.ts'

registerHooks({ resolve(specifier, context, nextResolve) {
  if (specifier.startsWith('@shared/')) return nextResolve(new URL(`../../shared/${specifier.slice(8)}.ts`, import.meta.url).href, context)
  if (specifier.startsWith('.') && context.parentURL && !/\.[a-z]+$/.test(specifier)) {
    const url = new URL(`${specifier}.ts`, context.parentURL)
    if (existsSync(url)) return nextResolve(url.href, context)
  }
  return nextResolve(specifier, context)
} })

const send = { state: 'notSent', text: "This wasn't sent", group: 'g1' }
const held = (id: string, data: Partial<Entry['data']> = {}): Entry => ({
  id, seq: 1, rev: 5, botId: 'b', threadId: null, kind: 'user', turn: 1, createdAt: 0, updatedAt: 0,
  data: { text: 'hi', status: 'failed', send, ...data },
})
const answer = (e: Entry, status: string, rev: number): Entry => ({ ...e, rev, data: { text: e.data.text, status, clientNonce: e.data.clientNonce } })

/** The real store methods over a bare object (the constructor wants a browser), with a host that answers `reply`. */
async function rig(entries: Entry[], reply: (e: Entry) => Promise<{ entry: Entry | null }>) {
  const { BotStore } = await import('./bot-store.ts')
  const { HeldRetries } = await import('./held-retries.ts')
  const calls: unknown[][] = []
  const sends: unknown[][] = []
  const errors: string[] = []
  const store = Object.create(BotStore.prototype) as InstanceType<typeof BotStore> & Record<string, any>
  Object.assign(store, {
    entries: new Map([['b', [...entries]]]), changed() {}, scheduleSave() {}, send: (...args: unknown[]) => { sends.push(args) },
    outgoingFiles: new Map(), outgoingPlaces: new Map(), outgoingBudgets: new Map(), outgoingEngines: new Map(),
  })
  const client = { callHost: async (method: string, params: { entryId: string }) => {
    calls.push([method, params])
    return reply(store.allEntries('b').find((e: Entry) => e.id === params.entryId)!)
  } }
  const retries = new HeldRetries(() => {}, (op) => op(client as never), (e) => (store as any).upsert(e),
    (e) => store.allEntries(e.botId).find((x: Entry) => x.id === e.id), (m) => errors.push(m))
  return { store, retries, calls, sends, errors, rows: () => store.allEntries('b') }
}

test('a double tap, on one message or two of a group, makes one call', async () => {
  let release!: () => void
  const gate = new Promise<void>((done) => { release = done })
  const { retries, calls, sends, rows } = await rig([held('a'), held('c')], async (e) => { await gate; return { entry: answer(e, 'queued', 6) } })
  const [a, c] = rows() as [Entry, Entry]
  const first = retries.retry(a)
  assert.equal(retries.running(c), true)
  await Promise.all([retries.retry(a), retries.retry(c)])
  release()
  await first
  assert.deepEqual(calls, [['retrySend', { botId: 'b', entryId: 'a' }]])
  assert.equal(sends.length, 0)
  assert.equal(retries.running(c), false)
})

for (const status of ['queued', 'sent']) {
  test(`another device already retried (the answer is ${status}): no error, one call, one row`, async () => {
    const { retries, calls, errors, rows } = await rig([held('a')], async (e) => ({ entry: answer(e, status, 6) }))
    const before = rows()[0]!
    await retries.retry(before)
    // A tap from a row drawn before the answer: it still holds the old entry.
    await retries.retry(before)
    assert.equal(calls.length, 1)
    assert.deepEqual(errors, [])
    assert.equal(rows().length, 1)
    assert.equal(rows()[0]!.data.status, status)
    assert.equal(rows()[0]!.data.send, undefined)
  })
}

test('an answer older than the live event does not put the row back to queued', async () => {
  let live!: () => void
  const { store, retries, rows } = await rig([held('a')], async (e) => { live(); return { entry: answer(e, 'queued', 6) } })
  live = () => (store as any).upsert(answer(held('a'), 'sent', 7))
  await retries.retry(rows()[0]!)
  assert.equal(rows()[0]!.data.status, 'sent')
})

test('an error keeps the row held, says why, and lets the person try again', async () => {
  const { retries, calls, sends, errors, rows } = await rig([held('a')], async () => { throw new Error('The agent from before the restart is still running.') })
  await retries.retry(rows()[0]!)
  assert.deepEqual(errors, ['The agent from before the restart is still running.'])
  assert.deepEqual(rows(), [held('a')])
  assert.equal(retries.running(rows()[0]!), false)
  assert.equal(calls.length, 1)
  await retries.retry(rows()[0]!)
  assert.equal(calls.length, 2)
  assert.equal(sends.length, 0)
})

test('Resend and Delete never touch a held message, with or without a clientNonce', async () => {
  const { store, sends, rows } = await rig([held('a', { clientNonce: 'n' }), held('c')], async () => ({ entry: null }))
  for (const e of rows()) { store.retry(e); store.discard(e) }
  assert.equal(sends.length, 0)
  assert.equal(rows().length, 2)
})

test('a failed message without send still resends and deletes, and Retry makes no call for it', async () => {
  const plain = held('a', { send: undefined, clientNonce: 'n' })
  const { store, retries, calls, sends, rows } = await rig([plain], async () => ({ entry: null }))
  await retries.retry(plain)
  assert.equal(calls.length, 0)
  store.retry(plain)
  assert.equal(sends.length, 1)
  assert.equal(rows().length, 0)
  store.entries.set('b', [plain])
  store.discard(plain)
  assert.equal(rows().length, 0)
})
