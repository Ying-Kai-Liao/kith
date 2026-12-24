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

/** A store with just what an invited person's room code touches (the real constructor wants a browser). */
async function rig(rooms: { id: string; name: string; agents: string[]; stay: number }[]) {
  const { BotStore } = await import('./bot-store.ts')
  const sent: unknown[][] = []
  const client = {
    myRooms: async () => rooms.map((r) => ({ ...r })),
    history: async () => { throw Object.assign(new Error('You are not in this room'), { status: 403 }) },
    send: async (...args: unknown[]) => { sent.push(args); throw new Error('stop') },
  }
  const store = Object.create(BotStore.prototype) as InstanceType<typeof BotStore> & Record<string, unknown>
  Object.assign(store, {
    client, retired: false, bots: new Map(), entries: new Map(), myRooms: new Map(), closedRooms: new Set(), closedRoomNames: new Map(), historyComplete: new Set(),
    hello: { grantedAgents: [{ agent: 'planner' }] }, isLoopback: false, fixedRoute: 'relay', outgoingFiles: new Map(), outgoingPlaces: new Map(),
    outgoingBudgets: new Map(), outgoingEngines: new Map(), roleHint: { cloudRole: 'member', hasToken: true },
    scheduleSave() {}, changed() {}, upsert() {}, markLocal() {}, onRosterChanged: null,
  })
  return { store, sent }
}

test("a person's rooms show as groups; one gone from a refresh closes it: cache dropped, name kept for the closed state", async () => {
  const rooms = [{ id: 'room-1', name: 'Studio', agents: ['planner'], stay: 7 }]
  const { store } = await rig(rooms)
  await store.refreshMyRooms()
  assert.equal(store.bots.get('room-1')?.kind, 'group')
  assert.deepEqual(store.roster.map((b) => b.id), ['room-1'])
  store.entries.set('room-1', [{ id: 'e', seq: 1 } as never])
  rooms.length = 0
  await store.refreshMyRooms()
  assert.equal(store.closedRooms.has('room-1'), true)
  assert.equal(store.closedRoomNames.get('room-1'), 'Studio')
  assert.equal(store.entries.has('room-1'), false)
  assert.equal(store.bots.has('room-1'), false)
})

test('a refused room call closes the view and drops the cache', async () => {
  const { store } = await rig([{ id: 'room-1', name: 'Studio', agents: [], stay: 7 }])
  await store.refreshMyRooms()
  store.entries.set('room-1', [{ id: 'e', seq: 1 } as never])
  await store.loadRoom('room-1')
  assert.equal(store.closedRooms.has('room-1'), true)
  assert.equal(store.entries.has('room-1'), false)
})

test('send in a room carries the stay', async () => {
  const { store, sent } = await rig([{ id: 'room-1', name: 'Studio', agents: ['planner'], stay: 7 }])
  await store.refreshMyRooms()
  Object.assign(store, { withLink: async (op: (c: unknown) => Promise<unknown>) => op(store.client) })
  store.send('hi @planner', 'room-1')
  await new Promise((resolve) => setTimeout(resolve, 10))
  assert.equal(sent.length, 1)
  assert.equal(sent[0]!.at(-1), 7)
})

test('a room cached from an earlier launch that the first list does not name is closed, and the closing is saved', async () => {
  const { store } = await rig([])
  let saved = 0
  Object.assign(store, { scheduleSave() { saved++ } })
  // What a launch restores: the cached room and its bot, with no list read yet.
  store.myRooms.set('room-1', { id: 'room-1', name: 'Studio', agents: [], stay: 7 })
  store.bots.set('room-1', (await import('@shared/models')).normalizeBot({ id: 'room-1', kind: 'group', name: 'Studio' }))
  // A cache from before rooms were kept has only the group bot.
  store.bots.set('room-old', (await import('@shared/models')).normalizeBot({ id: 'room-old', kind: 'group', name: 'Old' }))
  await store.refreshMyRooms()
  assert.equal(store.closedRooms.has('room-1'), true)
  assert.equal(store.closedRooms.has('room-old'), true)
  assert.equal(store.bots.size, 0)
  assert.ok(saved > 0)
})

test('a new stay drops the messages the old stay showed', async () => {
  const rooms = [{ id: 'room-1', name: 'Studio', agents: ['planner'], stay: 7 }]
  const { store } = await rig(rooms)
  await store.refreshMyRooms()
  store.entries.set('room-1', [{ id: 'old', seq: 3 } as never])
  await store.refreshMyRooms()
  assert.equal(store.entries.get('room-1')?.length, 1, 'the same stay keeps its messages')
  rooms[0]!.stay = 12
  await store.refreshMyRooms()
  assert.equal(store.entries.has('room-1'), false)
  assert.equal(store.myRooms.get('room-1')?.stay, 12)
})

test('a message in a room carries its pasted marks and no budget', async () => {
  const { store, sent } = await rig([{ id: 'room-1', name: 'Studio', agents: ['planner'], stay: 7 }])
  await store.refreshMyRooms()
  Object.assign(store, { withLink: async (op: (c: unknown) => Promise<unknown>) => op(store.client) })
  store.send('hi', 'room-1', null, [], 'n1', ['pasted bit'], false, null, null, 5)
  await new Promise((resolve) => setTimeout(resolve, 10))
  assert.deepEqual(sent[0]![5], ['pasted bit'])
  assert.equal(sent[0]![6], false)
  assert.equal(sent[0]![9], null)
})

test('a thread reply in a room goes out with its threadId', async () => {
  const { store, sent } = await rig([{ id: 'room-1', name: 'Studio', agents: ['planner'], stay: 7 }])
  await store.refreshMyRooms()
  Object.assign(store, { withLink: async (op: (c: unknown) => Promise<unknown>) => op(store.client) })
  store.send('hi', 'room-1', 'root-1')
  await new Promise((resolve) => setTimeout(resolve, 10))
  assert.equal(sent[0]![3], 'root-1')
})

test('unread from myRooms shows on the room row; an absent value is no badge', async () => {
  const rooms: { id: string; name: string; agents: string[]; stay: number; unread?: number }[] = [
    { id: 'room-1', name: 'Studio', agents: [], stay: 7, unread: 3 },
    { id: 'room-2', name: 'Lab', agents: [], stay: 8 },
  ]
  const { store } = await rig(rooms)
  await store.refreshMyRooms()
  assert.equal(store.bots.get('room-1')?.unread, 3)
  assert.equal(store.bots.get('room-2')?.unread, 0)
  rooms[0]!.unread = 0
  await store.refreshMyRooms()
  assert.equal(store.bots.get('room-1')?.unread, 0)
})

test("a member's Stop in a room reaches the host and never shows an error; unsend and new session stay home", async () => {
  const { store } = await rig([{ id: 'room-1', name: 'Studio', agents: [], stay: 7 }])
  await store.refreshMyRooms()
  const calls: [string, unknown][] = []
  let refused = true
  const c = { callHost: async (m: string, p: unknown) => { calls.push([m, p]); if (refused) throw new Error("That chat isn't yours.") } }
  Object.assign(store, { withLink: async (op: (c: unknown) => Promise<unknown>) => op(c), lastError: null })
  store.stop('room-1')
  store.stop('room-1')
  await new Promise((resolve) => setTimeout(resolve, 10))
  assert.deepEqual(calls.map(([m]) => m), ['stop', 'stop'])
  assert.equal(store.lastError, null)
  store.unsend({ id: 'e', botId: 'room-1' } as never)
  store.newSession('room-1')
  assert.equal(calls.length, 2)
  refused = false
})

test("an agent's reply author resolves from myRooms, falling back to 'A deleted bot'", async () => {
  const { store } = await rig([])
  store.myRooms.set('room-1', { id: 'room-1', name: 'Studio', agents: ['Planner'], agentList: [{ id: 'bot-9', name: 'Planner' }], stay: 7 })
  assert.equal(store.authorName('bot-9'), 'Planner')
  assert.equal(store.authorName('other'), 'A deleted bot')
  // A cache written before agentList (agents were names only) loads and names nobody by id.
  store.myRooms.set('room-1', { id: 'room-1', name: 'Studio', agents: ['Planner'], stay: 7 })
  assert.equal(store.authorName('bot-9'), 'A deleted bot')
})
