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
  assert.equal(old.changes(), 0)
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
