import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { HostClient } from '../client/host-client.ts'
import { WorkProjects } from './work-projects.ts'

const make = (client: Partial<Record<'workItems' | 'projectPage' | 'sendInProject', (...a: unknown[]) => Promise<unknown>>>) => {
  let changes = 0
  const store = new WorkProjects(() => changes++, (op) => op(client as unknown as HostClient))
  return { store, changes: () => changes }
}

test('Work is kept and announced; a host without it leaves the list as it was', async () => {
  const sections = [{ project: { id: 'kith', name: 'Kith' }, topics: [{ id: 't' }] }]
  const ok = make({ workItems: async () => ({ sections }) })
  await ok.store.load()
  assert.equal(ok.store.topicsOf('kith').length, 1)
  assert.equal(ok.changes(), 1)
  const old = make({ workItems: async () => { throw new Error('unknown method') } })
  await old.store.load()
  assert.deepEqual(old.store.sections, [])
  // One change, so Work leaves its loading shapes; a host without Work has answered, with nothing.
  assert.equal(old.changes(), 1)
  assert.deepEqual([old.store.answered, old.store.failed], [true, false])
  await old.store.load()
  assert.equal(old.changes(), 1)
})

test('a read that fails keeps the list and the time of the last good read, and is announced once', async () => {
  const sections = [{ project: { id: 'kith', name: 'Kith' }, topics: [{ id: 't' }] }]
  let fail = false
  const { store, changes } = make({ workItems: async () => { if (fail) throw new Error('timed out'); return { sections, counts: { agentRunsWithoutYou: 2, smallChats: 1 } } } })
  await store.load()
  const at = store.readAt
  assert.ok(at)
  assert.deepEqual(store.counts, { agentRunsWithoutYou: 2, smallChats: 1 })
  fail = true
  await store.load()
  await store.load()
  assert.deepEqual([store.failed, store.answered, store.readAt, store.topicsOf('kith').length, changes()], [true, true, at, 1, 2])
  fail = false
  await store.load()
  assert.equal(store.failed, false)
})

test('a computer that never answered is silent, not answered', async () => {
  const { store } = make({ workItems: async () => { throw new Error('timed out') } })
  await store.load()
  assert.deepEqual([store.answered, store.failed, store.readAt], [false, true, null])
})

test('projectPage: the answer, or null (the unbound page) on any error', async () => {
  const page = { bound: true, rev: 1 }
  assert.equal(await make({ projectPage: async () => page }).store.page('kith'), page)
  assert.equal(await make({ projectPage: async () => { throw new Error('unknown method') } }).store.page('kith'), null)
})

test('the dock sends a new task to the agent, filed in the project', async () => {
  const calls: unknown[][] = []
  const { store } = make({ sendInProject: async (...a) => { calls.push(a); return {} } })
  await store.send('coder', 'Ask about it', 'kith')
  assert.deepEqual(calls, [['coder', 'Ask about it', 'kith']])
})

test('a slow failure still marks the computer while a newer read is on its way, and an older answer never overwrites a newer one', async () => {
  const pending: { resolve: (v: unknown) => void; reject: (e: unknown) => void }[] = []
  const { store } = make({ workItems: () => new Promise((resolve, reject) => pending.push({ resolve, reject })) })
  const first = store.load()
  const second = store.load()
  pending[0].reject(new Error('timed out'))
  await first
  assert.equal(store.failed, true)
  const third = store.load()
  pending[2].resolve({ sections: [{ project: { id: 'new', name: 'New' }, topics: [] }] })
  await third
  pending[1].resolve({ sections: [{ project: { id: 'old', name: 'Old' }, topics: [] }] })
  await second
  assert.deepEqual([store.failed, store.sections[0].project?.id], [false, 'new'])
})
