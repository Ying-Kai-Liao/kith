import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'
import type { RoomRole, RoomRoutine } from '@shared/host-contract.gen'
import type { BotStore } from './bot-store'

registerHooks({ resolve(specifier, context, nextResolve) {
  if (specifier.startsWith('@shared/')) return nextResolve(new URL(`../../shared/${specifier.slice(8)}.ts`, import.meta.url).href, context)
  if (specifier.startsWith('.') && context.parentURL && !/\.[a-z]+$/.test(specifier)) {
    const url = new URL(`${specifier}.ts`, context.parentURL)
    if (existsSync(url)) return nextResolve(url.href, context)
  }
  return nextResolve(specifier, context)
} })

const roles: RoomRole[] = [
  { id: 'lead', name: 'Lead', holder: 'coder', reserved: true },
  { id: 'researcher', name: 'Researcher', holder: 'lab', reserved: false },
  { id: 'scribe', name: 'Scribe', holder: 'lab', reserved: false },
]
const routine = (over: Partial<RoomRoutine>): RoomRoutine => ({
  id: 'r1', room: 'room', role: 'researcher', holder: 'lab', name: 'Reading list', task: 'x', schedule: { cron: '0 17 * * 5' }, paused: false, nextAt: null, lastRun: null, ...over,
})

function rig(opts: { routines?: () => Promise<{ routines: RoomRoutine[] }> } = {}) {
  const calls: string[] = []
  let held = roles
  const client = {
    callHost: async (method: string, params: Record<string, unknown>) => {
      calls.push(`${method} ${JSON.stringify(params)}`)
      if (method === 'roomRoles') return { room: 'room', roles: held }
      if (method === 'setRoomRole') {
        await new Promise((resolve) => setTimeout(resolve, 5))
        held = params.agent ? held.map((r) => (r.id === params.role ? { ...r, holder: params.agent as string } : r)) : held.filter((r) => r.id !== params.role)
        return { room: 'room', roles: held }
      }
      if (method === 'roomRoutines') return (opts.routines ?? (async () => ({ routines: [routine({})] })))()
      throw new Error(`unexpected ${method}`)
    },
  }
  const store = { connection: { kind: 'online' }, client, isOwner: true } as unknown as BotStore
  return { store, calls }
}

test('an agent with several roles shows them on one line; one with none shows nothing', async () => {
  const { roleLine, rolesHeldBy } = await import('./group-routines-store.ts')
  assert.equal(roleLine(roles, 'lab'), 'Researcher, Scribe')
  assert.equal(roleLine(roles, 'coder'), 'Lead')
  assert.equal(roleLine(roles, 'designer'), null)
  assert.equal(rolesHeldBy(roles, 'lab').length, 2)
  assert.equal(roleLine([], 'lab'), null)
})

test('a role nobody holds is known from its routine, with its name said from the id', async () => {
  const { unheldRoles, routineLine } = await import('./group-routines-store.ts')
  const nobody = routine({ role: 'house-chief', holder: null })
  assert.deepEqual(unheldRoles([routine({}), nobody, routine({ id: 'r3', role: 'house-chief', holder: null })], roles), [{ id: 'house-chief', name: 'House chief' }])
  assert.equal(routineLine(nobody, roles), 'Nobody is House chief')
  assert.equal(routineLine(routine({ holder: null }), roles), 'Nobody is Researcher')
  assert.deepEqual(unheldRoles([routine({})], roles), [])
})

test('a row says its role and its last run', async () => {
  const { routineLine, lastRunWords } = await import('./group-routines-store.ts')
  const now = Date.UTC(2026, 11, 23, 12)
  assert.equal(routineLine(routine({}), roles, now), 'Researcher')
  assert.match(routineLine(routine({ lastRun: { state: 'done', at: now - 3_600_000 } }), roles, now), /^Researcher · done \w+/)
  assert.equal(lastRunWords({ state: 'running', at: now }, now), 'running now')
  assert.equal(lastRunWords({ state: 'queued', at: now }, now), 'queued')
  assert.equal(lastRunWords(null), null)
  for (const state of ['failed', 'skipped', 'stopped', 'interrupted'] as const) assert.match(lastRunWords({ state, at: now }, now)!, new RegExp(`^${state} `))
})

test('a run names the agent that ran it, and says why when it did not run', async () => {
  const { runLine } = await import('./group-routines-store.ts')
  const name = (id: string) => (id === 'lab' ? 'lab' : null)
  assert.equal(runLine({ id: 'a', state: 'done', at: 1, agent: 'lab' }, name), 'lab')
  assert.equal(runLine({ id: 'b', state: 'failed', at: 1, agent: 'lab', detail: 'Timed out.' }, name), 'lab · failed · Timed out.')
  assert.equal(runLine({ id: 'c', state: 'skipped', at: 1, agent: null, detail: 'Nobody holds the role Researcher.' }, name), 'Skipped · Nobody holds the role Researcher.')
  assert.equal(runLine({ id: 'd', state: 'done', at: 1, agent: 'gone' }, name), 'Done')
})

test('the routines hide when the host says they are not available yet, the roles stay', async () => {
  const { GroupRoutinesModel, GROUP_ROUTINES_UNAVAILABLE } = await import('./group-routines-store.ts')
  const { store } = rig({ routines: async () => { throw new Error(GROUP_ROUTINES_UNAVAILABLE) } })
  const model = new GroupRoutinesModel(store, 'room')
  await model.load()
  assert.equal(model.routinesAvailable, false)
  assert.deepEqual(model.routines, [])
  assert.equal(model.roles.length, 3)
  assert.equal(model.error, null)
})

test('an older host answering 404 hides the routines too, and is not asked again', async () => {
  const { GroupRoutinesModel } = await import('./group-routines-store.ts')
  const { store, calls } = rig({ routines: async () => { throw Object.assign(new Error('not found'), { status: 404 }) } })
  const model = new GroupRoutinesModel(store, 'room')
  await model.load()
  await model.load()
  assert.equal(model.routinesAvailable, false)
  assert.equal(calls.filter((c) => c.startsWith('roomRoutines')).length, 1)
})

test('a routine whose holder is null reads as nobody, a held one keeps its holder', async () => {
  const { GroupRoutinesModel, holderOf } = await import('./group-routines-store.ts')
  const { store } = rig({ routines: async () => ({ routines: [routine({}), routine({ id: 'r2', holder: null })] }) })
  const model = new GroupRoutinesModel(store, 'room')
  await model.load()
  assert.equal(model.routinesAvailable, true)
  assert.deepEqual(model.routines.map(holderOf), ['lab', null])
})

test('handing a role over shows the answer as it comes, and a double tap sends one call', async () => {
  const { GroupRoutinesModel } = await import('./group-routines-store.ts')
  const { store, calls } = rig()
  const model = new GroupRoutinesModel(store, 'room')
  await model.load()
  const [first, second] = await Promise.all([model.setRole('researcher', 'coder'), model.setRole('researcher', 'coder')])
  assert.deepEqual([first, second], [true, false])
  assert.equal(calls.filter((c) => c.startsWith('setRoomRole')).length, 1)
  assert.equal(model.roles.find((r) => r.id === 'researcher')?.holder, 'coder')
})

test('removing a role is setRoomRole with no agent; the role leaves the list', async () => {
  const { GroupRoutinesModel } = await import('./group-routines-store.ts')
  const { store, calls } = rig()
  const model = new GroupRoutinesModel(store, 'room')
  await model.load()
  assert.equal(await model.setRole('scribe', null), true)
  assert.match(calls.find((c) => c.startsWith('setRoomRole'))!, /"agent":null/)
  assert.equal(model.roles.some((r) => r.id === 'scribe'), false)
})

test('a room with no roles loads as an empty list', async () => {
  const { GroupRoutinesModel, roleLine } = await import('./group-routines-store.ts')
  const client = { callHost: async (method: string) => (method === 'roomRoles' ? { room: 'room', roles: [] } : { routines: [] }) }
  const model = new GroupRoutinesModel({ connection: { kind: 'online' }, client, isOwner: true } as unknown as BotStore, 'room')
  await model.load()
  assert.deepEqual(model.roles, [])
  assert.equal(roleLine(model.roles, 'lab'), null)
})

test('nothing is asked for anyone but the owner', async () => {
  const { GroupRoutinesModel } = await import('./group-routines-store.ts')
  const { store, calls } = rig()
  const model = new GroupRoutinesModel({ ...store, isOwner: false, connection: { kind: 'online' }, client: store.client } as unknown as BotStore, 'room')
  await model.load()
  assert.deepEqual(calls, [])
})
