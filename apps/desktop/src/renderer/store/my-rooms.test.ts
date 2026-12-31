import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'
import { rowAlert } from '../views/crew/row-alert.ts'
import { ROOMS_AGAIN_MS } from './rooms-again.ts'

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
    connection: { kind: 'connecting' }, readingViews: new Map(),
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

test("a member's Stop in a room reaches the host and never shows an error; new session stays home", async () => {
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

test("a room's counts reach its row, an older host's row has none, and a first read keeps what the stream brought", async () => {
  const rooms = [{ id: 'room-1', name: 'Studio', agents: ['planner'], stay: 7, unread: 3, unreadPeople: 2 }, { id: 'room-2', name: 'Old', agents: [], stay: 1 }]
  const { store } = await rig(rooms)
  store.entries.set('room-1', [{ id: 'e', seq: 1, createdAt: 9 } as never])
  await store.refreshMyRooms()
  assert.equal(store.bots.get('room-1')?.unreadPeople, 2)
  assert.equal('unreadPeople' in store.bots.get('room-2')!, false)
  assert.equal(store.entries.has('room-1'), true)
})

test('mute shows at once, survives a list read in flight, and is put back when the host refuses', async () => {
  const { store } = await rig([{ id: 'room-1', name: 'Studio', agents: [], stay: 7, muted: false } as never])
  await store.refreshMyRooms()
  let answer: (error?: Error) => void = () => {}
  Object.assign(store, {
    connection: { kind: 'online' }, heldDrop: null, muting: new Map(),
    client: { ...store.client, myRooms: async () => [{ id: 'room-1', name: 'Studio', agents: [], stay: 7, muted: false }], muteRoom: () => new Promise<void>((ok, no) => { answer = (e) => (e ? no(e) : ok()) }) },
  })
  const row = store.bots.get('room-1')
  const done = store.muteRoom('room-1', true)
  assert.equal(store.myRooms.get('room-1')?.muted, true)
  assert.notEqual(store.bots.get('room-1'), row, 'the row redraws')
  await store.refreshMyRooms()
  assert.equal(store.myRooms.get('room-1')?.muted, true)
  answer(new Error('no'))
  assert.equal(await done, false)
  assert.equal(store.myRooms.get('room-1')?.muted, false)
})

test('a host that cannot mute is never asked', async () => {
  const { store } = await rig([{ id: 'room-1', name: 'Studio', agents: [], stay: 7 }])
  await store.refreshMyRooms()
  assert.equal(await store.muteRoom('room-1', true), false)
})

test('older host: no unreadPeople, no muted, no muteRoom: rows as before, nothing asked of it, and no read loop', async () => {
  const { store } = await rig([{ id: 'room-1', name: 'Studio', agents: ['planner'], stay: 7, unread: 2 } as never])
  let reads = 0
  let marked = 0
  Object.assign(store, {
    connection: { kind: 'online' }, heldDrop: null, lastError: null, readingViews: new Map([['view', { botId: 'room-1', thread: null }]]),
    client: {
      myRooms: async () => (reads++, [{ id: 'room-1', name: 'Studio', agents: ['planner'], stay: 7, unread: 2 }]),
      callHost: async (method: string) => (assert.equal(method, 'markRead'), marked++, {}),
      muteRoom: async () => assert.fail('muteRoom must not be called'),
    },
  })
  await store.refreshMyRooms()
  await new Promise((r) => setTimeout(r, ROOMS_AGAIN_MS + 100))
  const bot = store.bots.get('room-1')!
  // The count never drops on this host: the chat is marked once per read, and marking reads nothing again.
  assert.deepEqual([reads, marked], [1, 1])
  assert.equal('unreadPeople' in bot, false)
  assert.deepEqual(rowAlert({ group: true, unread: 2, unreadPeople: bot.unreadPeople, waiting: 0, muted: store.myRooms.get('room-1')?.muted === true }),
    { count: 0, dot: true, bold: false, muted: false, label: 'Unread' })
  assert.equal(bot.unread, 0)
  assert.equal(await store.muteRoom('room-1', true), false)
  assert.equal(store.lastError, null)
})
