import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'
import type { BotStore } from './bot-store'

registerHooks({ resolve(specifier, context, nextResolve) {
  if (specifier.startsWith('@shared/')) return nextResolve(new URL(`../../shared/${specifier.slice(8)}.ts`, import.meta.url).href, context)
  if (specifier.startsWith('.') && context.parentURL && !/\.[a-z]+$/.test(specifier)) {
    const url = new URL(`${specifier}.ts`, context.parentURL)
    if (existsSync(url)) return nextResolve(url.href, context)
  }
  return nextResolve(specifier, context)
} })

/** A host that records calls; `people` answers with whether the person is revoked right now. */
function rig(opts: { failUnrevoke?: string } = {}) {
  const calls: string[] = []
  let revoked = false
  const client = {
    revokePerson: async (id: string) => { calls.push(`revoke ${id}`); revoked = true },
    unrevokePerson: async (id: string) => {
      calls.push(`unrevoke ${id}`)
      await new Promise((resolve) => setTimeout(resolve, 5))
      if (opts.failUnrevoke) throw new Error(opts.failUnrevoke)
      revoked = false
    },
    listPeople: async () => ({ ownerPhoto: null, people: [{ personId: 'sam', name: 'Sam', agents: {}, everyoneAgents: {}, createdAt: 1, projects: [], joined: true, openInvites: 0, devices: [], autoBots: false, revoked }] }),
    invites: async () => [],
  }
  const store = { connection: { kind: 'online' }, client, ready: async () => client } as unknown as BotStore
  return { store, calls }
}

test('removing a person offers Undo, and Undo restores them', async () => {
  const { PeopleModel } = await import('./people-store.ts')
  const { store, calls } = rig()
  const model = new PeopleModel(store)
  await model.load()
  await model.removePerson('sam')
  assert.deepEqual(model.removed, { personId: 'sam', name: 'Sam' })
  assert.equal(model.people[0]!.revoked, true)
  await model.restorePerson('sam')
  assert.equal(model.removed, null)
  assert.equal(model.people[0]!.revoked, false)
  assert.deepEqual(calls, ['revoke sam', 'unrevoke sam'])
})

test('a double click on Undo sends one call', async () => {
  const { PeopleModel } = await import('./people-store.ts')
  const { store, calls } = rig()
  const model = new PeopleModel(store)
  await model.removePerson('sam')
  await Promise.all([model.restorePerson('sam'), model.restorePerson('sam')])
  assert.equal(calls.filter((c) => c.startsWith('unrevoke')).length, 1)
})

test('a failed Undo shows the host reason and keeps the banner', async () => {
  const { PeopleModel } = await import('./people-store.ts')
  const { store } = rig({ failUnrevoke: 'Sam was removed for good.' })
  const model = new PeopleModel(store)
  await model.removePerson('sam')
  await model.restorePerson('sam')
  assert.equal(model.error, 'Sam was removed for good.')
  assert.equal(model.removed?.personId, 'sam')
})

test('parsePeople keeps a null createdAt and everyoneAgents apart from own agents', async () => {
  const { parsePeople } = await import('@shared/people')
  const [p] = parsePeople({ people: [{ personId: 'lee', name: 'Lee', agents: { ada: 'member' }, everyoneAgents: { bot: 'guest' }, createdAt: null, projects: [], devices: [], joined: false, openInvites: 0 }] })
  assert.equal(p!.createdAt, null)
  assert.deepEqual(p!.agents, { ada: 'member' })
  assert.deepEqual(p!.everyoneAgents, { bot: 'guest' })
})

test('removing an agent sends only the person\'s own rows, never the everyone row', async () => {
  const { PeopleModel } = await import('./people-store.ts')
  const sent: Record<string, string>[] = []
  const person = { personId: 'lee', name: 'Lee', agents: { ada: 'member', zed: 'guest' }, everyoneAgents: { bot: 'guest' }, createdAt: null, projects: [], joined: false, openInvites: 0, devices: [], autoBots: false, revoked: false }
  const client = {
    listPeople: async () => ({ ownerPhoto: null, people: [person] }),
    invites: async () => [],
    setPersonAccess: async (_id: string, agents: Record<string, string>) => { sent.push(agents) },
  }
  const model = new PeopleModel({ connection: { kind: 'online' }, client, ready: async () => client } as unknown as BotStore)
  await model.load()
  await model.removeAgent(model.people[0]!, 'zed')
  assert.deepEqual(sent, [{ ada: 'member' }])
})

test('a failed load is an error to retry, not an empty list', async () => {
  const { PeopleModel } = await import('./people-store.ts')
  let fail = true
  const client = {
    listPeople: async () => { if (fail) throw new Error('kith-auth unreadable'); return { ownerPhoto: null, people: [] } },
    invites: async () => [],
  }
  const model = new PeopleModel({ connection: { kind: 'online' }, client, ready: async () => client } as unknown as BotStore)
  await model.load()
  assert.equal(model.loadFailed, true)
  assert.equal(model.error, 'kith-auth unreadable')
  fail = false
  await model.load()
  assert.equal(model.loadFailed, false)
  assert.equal(model.error, null)
})

test('a person\'s limit is read, saved once on a double click, and null means no limit', async () => {
  const { PeopleModel } = await import('./people-store.ts')
  const sent: (number | null)[] = []
  const client = {
    personLimit: async () => ({ budget: 20, spent: 4.12, month: 'December' }),
    setPersonLimit: async (_id: string, budget: number | null) => {
      sent.push(budget)
      await new Promise((resolve) => setTimeout(resolve, 5))
      return { budget, spent: 4.12, month: 'December' }
    },
  }
  const model = new PeopleModel({ connection: { kind: 'online' }, client, ready: async () => client } as unknown as BotStore)
  await model.loadLimit('sam')
  assert.equal(model.limits.sam!.budget, 20)
  const [first, second] = await Promise.all([model.setLimit('sam', null), model.setLimit('sam', null)])
  assert.deepEqual([first, second], [true, false])
  assert.deepEqual(sent, [null])
  assert.equal(model.limits.sam!.budget, null)
})

test('a failed limit save keeps the old limit and shows the host reason', async () => {
  const { PeopleModel } = await import('./people-store.ts')
  const client = {
    personLimit: async () => ({ budget: 20, spent: 0, month: null }),
    setPersonLimit: async () => { throw new Error('`budget` is dollars a month, or null for no limit') },
  }
  const model = new PeopleModel({ connection: { kind: 'online' }, client, ready: async () => client } as unknown as BotStore)
  await model.loadLimit('sam')
  assert.equal(await model.setLimit('sam', 5), false)
  assert.equal(model.limits.sam!.budget, 20)
  assert.match(model.error ?? '', /dollars a month/)
})

test('a host without personLimit leaves the row out', async () => {
  const { PeopleModel } = await import('./people-store.ts')
  const client = { personLimit: async () => { throw new Error('unknown method') } }
  const model = new PeopleModel({ connection: { kind: 'online' }, client } as unknown as BotStore)
  await model.loadLimit('sam')
  assert.equal(model.limits.sam, undefined)
})

test('the limit row words: no limit, a dollar amount, and the parse of a bad answer', async () => {
  const { parsePersonCap, personCapLine, personCapUsed } = await import('@shared/usage-limits')
  assert.equal(personCapLine(parsePersonCap({ budget: null, spent: 0 })), 'No limit')
  assert.equal(personCapLine(parsePersonCap({ budget: 20, spent: 4.12, month: 'December' })), '$20')
  assert.equal(personCapLine(null), '')
  assert.equal(parsePersonCap({ budget: 'x', spent: 'y' }).budget, null)
  assert.equal(personCapUsed(parsePersonCap({ budget: 20, spent: 4.12, month: 'December' })), '$4.12 used in December, at API prices')
})

test('a save never sends group projects, and a host without the field reads as none', async () => {
  const { PeopleModel } = await import('./people-store.ts')
  const { parsePeople, groupProjectRows } = await import('@shared/people')
  const [old] = parsePeople({ people: [{ personId: 'a', name: 'A', agents: {}, projects: ['own'] }] })
  assert.deepEqual(old!.groupProjects, [])
  const [p] = parsePeople({ people: [{ personId: 'lee', name: 'Lee', agents: { ada: 'member', zed: 'guest' }, projects: ['own'], groupProjects: [{ project: 'kith', room: 'g1', roomName: 'Run club' }, { project: 'kith', room: 'g2', roomName: 'Crit' }] }] })
  assert.deepEqual(p!.projects, ['own'])
  assert.deepEqual(groupProjectRows(p!), [{ project: 'kith', via: 'via Run club, Crit' }])
  const sent: unknown[][] = []
  const client = { listPeople: async () => ({ ownerPhoto: null, people: [p] }), invites: async () => [], setPersonAccess: async (...a: unknown[]) => { sent.push(a) } }
  const model = new PeopleModel({ connection: { kind: 'online' }, client, ready: async () => client } as unknown as BotStore)
  await model.load()
  await model.removeAgent(model.people[0]!, 'zed')
  await model.setAccess('lee', { ada: 'member' })
  assert.equal(JSON.stringify(sent).includes('kith'), false)
  assert.equal(sent.every((a) => a[2] === undefined), true)
})
