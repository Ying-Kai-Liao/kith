import assert from 'node:assert/strict'
import { test } from 'node:test'
import { ModelLists, type ModelSource } from './model-lists.ts'

const engines = { engines: ['claude', 'codex'].map((id) => ({ id, name: id, installed: true, acp: ['registry'] })) }
const answer = (id: string) => ({ models: [{ id }], effortLevels: [] })

function storage(initial: Record<string, string> = {}) {
  const kept = new Map(Object.entries(initial))
  return { kept, getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v) }
}

function source(over: Partial<ModelSource> = {}) {
  const calls: string[] = []
  const s: ModelSource = {
    engines: async () => engines,
    models: async (e) => (calls.push(e), answer(`${e}-model`)),
    signedOut: async () => false,
    ...over,
  }
  return { s, calls }
}

test('lists are cached per computer and drawn at once', async () => {
  const kept = storage()
  const first = new ModelLists('mac', source().s, kept)
  await first.loadEngines()
  await first.load('codex')
  const again = new ModelLists('mac', source().s, kept)
  assert.deepEqual(again.get().engines?.map((e) => e.id), ['claude', 'codex'])
  assert.equal(again.list('codex').catalog?.models[0]?.id, 'codex-model')
  assert.equal(new ModelLists('other', source().s, kept).get().engines, null)
  assert.equal(new ModelLists('mac', source().s, storage({ 'kith.modelPicker.mac.engines': '{' })).get().engines, null)
})

test('one load at a time per engine, and a search loads only what is missing, one by one', async () => {
  const { s, calls } = source()
  const lists = new ModelLists('mac', s, storage())
  await Promise.all([lists.load('codex'), lists.load('codex')])
  assert.deepEqual(calls, ['codex'])
  await lists.loadMissing(['claude', 'codex', 'claude'])
  assert.deepEqual(calls, ['codex', 'claude'])
})

test('a failed refresh keeps the cached list; signed out only when the computer says so', async () => {
  let fail = false
  const { s } = source({
    models: async () => {
      if (fail) throw new Error('boom')
      return answer('a')
    },
  })
  const lists = new ModelLists('mac', s, storage())
  await lists.load('codex')
  fail = true
  await lists.load('codex')
  assert.deepEqual([lists.list('codex').error, lists.list('codex').signedOut, lists.list('codex').catalog?.models.length], ['boom', false, 1])
  lists.use({ ...s, signedOut: async () => true })
  await lists.load('codex')
  assert.equal(lists.list('codex').signedOut, true)
})

test('a signed-out engine offers no cached model, and gets them back once it lists again', async () => {
  let out = false
  const { s } = source({
    models: async () => {
      if (out) throw new Error('Authentication required')
      return answer('a')
    },
    signedOut: async () => out,
  })
  const lists = new ModelLists('mac', s, storage())
  await lists.load('codex')
  out = true
  await lists.load('codex')
  assert.deepEqual([lists.list('codex').signedOut, lists.list('codex').catalog, lists.list('codex').error], [true, null, 'Authentication required'])
  out = false
  await lists.load('codex')
  assert.equal(lists.list('codex').catalog?.models[0]?.id, 'a')
})
