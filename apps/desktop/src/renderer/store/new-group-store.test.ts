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

const person = (personId: string, name: string, held: string[]) => ({
  personId, name, agents: Object.fromEntries(held.map((a) => [a, 'guest' as const])), everyoneAgents: {}, createdAt: 1, projects: [],
  joined: true, openInvites: 0, devices: [], autoBots: false, revoked: false,
})
const house = { id: 'house', name: 'house' }
const finance = { id: 'finance', name: 'finance' }
const ines = person('ines', 'Ines', ['house'])
const ben = person('ben', 'Ben', ['house', 'finance'])

/** A host that fails what `fail` names (`give`, `add ben`, `link`) until the name is taken out again. */
function rig(fail = new Set<string>()) {
  const calls: string[] = []
  const drafts = new Map<string, string>()
  const refuse = (what: string) => {
    if (fail.has(what)) throw new Error('offline')
  }
  const client = {
    listPeople: async () => ({ people: [ines, ben] }),
    people: async () => [ines, ben],
    invites: async () => [],
    roomPeople: async () => ({ enabled: true, gen: 1, people: [] }),
    setPersonAccess: async (id: string, agents: Record<string, string>) => {
      refuse('give')
      calls.push(`access ${id} ${JSON.stringify(agents)}`)
    },
    addRoomPerson: async (room: string, id: string) => {
      refuse(`add ${id}`)
      calls.push(`add ${room} ${id}`)
    },
    createInvite: async (_who: object, agents: Record<string, string>, rooms: string[]) => {
      refuse('link')
      calls.push(`invite ${JSON.stringify(agents)} ${rooms.join()}`)
      return { inviteId: 'i1', link: 'https://example.invalid/i1' }
    },
  }
  const store = {
    connection: { kind: 'online' }, isOwner: true, client, ready: async () => client, hostName: 'Studio',
    composerDrafts: {
      get: (room: string) => drafts.get(room) ?? '',
      set: (room: string, _thread: null, text: string) => void drafts.set(room, text),
    },
    send: (text: string, room: string) => void calls.push(`send ${room} ${text}`),
  } as unknown as BotStore
  return { store, calls, drafts, fail }
}

const picks = { people: [ines, ben], agents: [house, finance], roles: {}, link: null, message: 'Hello' }

test('everyone picked is given what their row named, added to this group, and then the first message goes', async () => {
  const { NewGroupModel } = await import('./new-group-store.ts')
  const { store, calls, drafts } = rig()
  const model = new NewGroupModel(store, 'room-1')
  await model.start({ ...picks, link: 'guest' })
  assert.deepEqual(calls, [
    'access ines {"house":"guest","finance":"guest"}',
    'add room-1 ines',
    'add room-1 ben',
    'send room-1 Hello',
    'invite {"house":"guest","finance":"guest"} room-1',
  ])
  assert.equal(drafts.get('room-1'), '')
  assert.equal(model.showingLink, true)
})

test('a failed give leaves that person out, says so, and holds the message; Try again repeats only that', async () => {
  const { NewGroupModel } = await import('./new-group-store.ts')
  const { notInCard } = await import('../../shared/new-group.ts')
  const { store, calls, drafts, fail } = rig(new Set(['give']))
  const model = new NewGroupModel(store, 'room-1')
  await model.start(picks)
  assert.deepEqual(calls, ['add room-1 ben'])
  assert.deepEqual(notInCard(model.people, model.linkFailed), {
    title: "Ines isn't in the group yet",
    lines: ["Couldn't give Ines finance. Studio didn't answer."],
  })
  assert.equal(drafts.get('room-1'), 'Hello')
  fail.clear()
  calls.length = 0
  await model.retry()
  assert.deepEqual(calls, ['access ines {"house":"guest","finance":"guest"}', 'add room-1 ines'], 'and no message by itself')
  assert.equal(notInCard(model.people, model.linkFailed), null)
})

test('closing the card while others are still being added does nothing: the message stays in the box', async () => {
  const { NewGroupModel } = await import('./new-group-store.ts')
  const { store, calls, drafts } = rig(new Set(['add ines']))
  const model = new NewGroupModel(store, 'room-1')
  const client = (store as unknown as { client: { addRoomPerson: (room: string, id: string) => Promise<void> } }).client
  const add = client.addRoomPerson
  client.addRoomPerson = async (room, id) => {
    if (id === 'ben') model.dismiss()
    await add(room, id)
  }
  await model.start(picks)
  assert.equal(calls.some((c) => c.startsWith('send')), false)
  assert.equal(drafts.get('room-1'), 'Hello')
  assert.equal(model.people.find((j) => j.personId === 'ines')?.step, 'add', 'and Ines is still there to try again')
  model.dismiss()
  assert.deepEqual(model.people.map((j) => j.personId), ['ben'], 'once it is over, closing works')
})

test('someone given the agents who could not join is only added by Try again, not given them twice', async () => {
  const { NewGroupModel } = await import('./new-group-store.ts')
  const { notInCard } = await import('../../shared/new-group.ts')
  const { store, calls, fail } = rig(new Set(['add ines']))
  const model = new NewGroupModel(store, 'room-1')
  await model.start(picks)
  assert.deepEqual(calls, ['access ines {"house":"guest","finance":"guest"}', 'add room-1 ben'])
  assert.deepEqual(notInCard(model.people, model.linkFailed)?.lines, ["Ines can use finance now, but couldn't join."])
  fail.clear()
  calls.length = 0
  await model.retry()
  assert.deepEqual(calls, ['add room-1 ines'])
})

test('a link that could not be made is tried again alone; closing the card drops it', async () => {
  const { NewGroupModel } = await import('./new-group-store.ts')
  const { store, calls, fail } = rig(new Set(['link']))
  const model = new NewGroupModel(store, 'room-1')
  await model.start({ ...picks, people: [], link: 'member', message: '' })
  assert.notEqual(model.linkFailed, null)
  fail.clear()
  await model.retry()
  assert.deepEqual(calls, ['invite {"house":"member","finance":"member"} room-1'])

  const again = rig(new Set(['link']))
  const closed = new NewGroupModel(again.store, 'room-2')
  await closed.start({ ...picks, people: [], link: 'member', message: '' })
  closed.dismiss()
  again.fail.clear()
  await closed.retry()
  assert.deepEqual(again.calls, [])
})

test('a first message the owner edited meanwhile stays in the box', async () => {
  const { NewGroupModel } = await import('./new-group-store.ts')
  const { store, calls, drafts } = rig()
  const client = (store as unknown as { client: { addRoomPerson: (room: string, id: string) => Promise<void> } }).client
  const add = client.addRoomPerson
  client.addRoomPerson = async (room, id) => {
    drafts.set(room, 'Hello there')
    await add(room, id)
  }
  await new NewGroupModel(store, 'room-1').start(picks)
  assert.equal(calls.some((c) => c.startsWith('send')), false)
  assert.equal(drafts.get('room-1'), 'Hello there')
})
