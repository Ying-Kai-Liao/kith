import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { KithBridge } from '../../shared/ipc'
import type { HostClient } from '../client/host-client.ts'
import { ProjectFiles } from './project-files.ts'

type Bridge = NonNullable<KithBridge['projectFiles']>
const list = (project: string, ...names: string[]) => ({ project: { id: project, name: project }, files: names.map((n) => ({ id: n, name: n, kind: 'file' as const, changedAt: 1 })), total: names.length, more: false })
const file = { id: 'a.md', name: 'a.md', kind: 'file' as const, changedAt: 1 }

function make(client: Partial<Record<'projectFiles' | 'projectFileRead', (...a: unknown[]) => Promise<unknown>>>, bridge: Partial<Bridge> = {}) {
  let changes = 0
  const store = new ProjectFiles('mini', () => changes++, (op) => op(client as unknown as HostClient), () => bridge as Bridge)
  return { store, changes: () => changes }
}

test("Work asks for three a project; a failed read keeps the names and their time; an old host has none and no error", async () => {
  let fail: Error | null = null
  const asked: unknown[] = []
  const { store, changes } = make({
    projectFiles: async (params) => {
      asked.push(params)
      if (fail) throw fail
      return { projects: [list('kith', 'a')] }
    },
  })
  await store.loadRecent()
  assert.deepEqual(asked, [{ limit: 3 }])
  const readAt = store.recent.get('kith')!.readAt
  fail = new Error("Can't reach your computer.")
  await store.loadRecent()
  await store.loadRecent()
  assert.deepEqual([store.recentFailed, store.recent.get('kith')!.readAt, changes()], [true, readAt, 2])
  fail = new Error('unknown method')
  await store.loadRecent()
  assert.deepEqual([store.recentFailed, store.recent.size], [false, 0])
})

test('a page read: a project this computer lacks is empty, a failed read keeps what it had', async () => {
  let fail: Error | null = new Error('There is no project with that id on this computer.')
  const { store } = make({
    projectFiles: async () => {
      if (fail) throw fail
      return { projects: [list('kith', 'a')] }
    },
  })
  await store.loadProject('kith')
  assert.deepEqual([store.full.get('kith')!.files.length, store.fullFailed.has('kith')], [0, false])
  fail = null
  await store.loadProject('kith')
  fail = new Error('The host couldn’t read its projects.')
  await store.loadProject('kith')
  assert.deepEqual([store.full.get('kith')!.files.length, store.fullFailed.has('kith')], [1, true])
})

test("another computer's file is fetched once, in chunks, and a second click starts nothing", async () => {
  const written: number[] = []
  let reads = 0
  let release!: () => void
  const held = new Promise<void>((r) => (release = r))
  const size = 384 * 1024 + 2
  const { store } = make(
    {
      projectFileRead: async (_p, _id, offset) => {
        reads++
        await held
        return { size, data: Buffer.alloc(Math.min(384 * 1024, size - (offset as number))).toString('base64') }
      },
    },
    { begin: async () => 'h', write: async (_h, offset) => void written.push(offset), finish: async () => ({ error: null }), cancel: async () => {} },
  )
  const first = store.open('kith', file, false)
  await store.open('kith', file, false)
  assert.equal(store.opening('kith', 'a.md')?.kind, 'getting')
  release()
  await first
  assert.deepEqual([reads, written, store.opening('kith', 'a.md')], [2, [0, 384 * 1024], undefined])
})

test("a host's refusal is said in its words, a lost link in none", async () => {
  const refuse = (status: number, message: string) => make({ projectFileRead: async () => { throw Object.assign(new Error(message), { status }) } })
  const large = refuse(400, 'That file is too large to open here (over 100 MB).')
  await large.store.open('kith', file, false)
  const lost = refuse(0, "Can't reach your computer.")
  await lost.store.open('kith', file, false)
  const said = (s: ProjectFiles) => {
    const o = s.opening('kith', 'a.md')
    return o?.kind === 'failed' ? [o.message, o.refused] : 'none'
  }
  // Only a refusal takes "Try again" away.
  assert.deepEqual([said(large.store), said(lost.store)], [['That file is too large to open here (over 100 MB).', true], [null, false]])
})

test("this Mac's file goes to the main process by project and id only", async () => {
  const calls: unknown[][] = []
  const { store } = make({}, { open: async (...args) => (calls.push(args), { error: 'That file is no longer on the host computer.' }) })
  await store.open('kith', { ...file, path: '/somewhere/a.md' } as typeof file, true)
  assert.deepEqual(calls, [['kith', 'a.md']])
  const opening = store.opening('kith', 'a.md')
  assert.equal(opening?.kind === 'failed' && opening.refused, true)
})
