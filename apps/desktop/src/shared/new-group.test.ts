import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'
import type { Person } from './people.ts'

registerHooks({ resolve(specifier, context, nextResolve) {
  if (specifier.startsWith('.') && context.parentURL && !/\.[a-z]+$/.test(specifier)) {
    const url = new URL(`${specifier}.ts`, context.parentURL)
    if (existsSync(url)) return nextResolve(url.href, context)
  }
  return nextResolve(specifier, context)
} })

const load = () => import('./new-group.ts')

const house = { id: 'house', name: 'house' }
const finance = { id: 'finance', name: 'finance' }
const agents = [house, finance]
const person = (personId: string, name: string, held: string[], extra: Partial<Person> = {}): Person => ({
  personId, name, agents: Object.fromEntries(held.map((a) => [a, 'guest' as const])), everyoneAgents: {}, createdAt: 1, projects: [],
  joined: true, openInvites: 0, devices: [], autoBots: false, revoked: false, ...extra,
})
const ines = person('ines', 'Ines Duarte', ['house'])
const ben = person('ben', 'Ben', ['house', 'finance'])

test('one request id over every try of the same Create, another for other agents or another name', async () => {
  const { groupRequest } = await load()
  let n = 0
  const id = () => `id-${++n}`
  const first = groupRequest(null, ['b1', 'b2'], 'Launch', id)
  assert.equal(groupRequest(first, ['b2', 'b1'], 'Launch', id).id, first.id, 'the lost answer and a second Create')
  assert.notEqual(groupRequest(first, ['b1'], 'Launch', id).id, first.id)
  assert.notEqual(groupRequest(first, ['b1', 'b2'], 'Launch 2', id).id, first.id)
})

test('each person gets exactly the agents their row named, with the role chosen for them', async () => {
  const { joiningOf, getsLine } = await load()
  const [i, b] = joiningOf([ines, ben], agents, { ines: 'member' })
  assert.deepEqual([i!.gives, i!.role, i!.step], [[finance], 'member', 'give'])
  assert.deepEqual([b!.gives, b!.role, b!.step], [[], 'guest', 'add'])
  assert.equal(getsLine(i!.gives), 'Gets finance')
  assert.equal(getsLine(b!.gives), null)
})

test('the grant is added to what they hold now, lowers nothing, and gives no agent the row did not name', async () => {
  const { rolesToGive } = await load()
  const now = person('ines', 'Ines', ['house', 'writer'])
  assert.deepEqual(rolesToGive(now, { gives: [finance], role: 'guest' }), { house: 'guest', writer: 'guest', finance: 'guest' })
  // house was taken back after the row was drawn: it was not named, so it stays taken back.
  assert.deepEqual(rolesToGive(person('ines', 'Ines', []), { gives: [finance], role: 'member' }), { finance: 'member' })
  assert.equal(rolesToGive(person('ines', 'Ines', ['finance']), { gives: [finance], role: 'member' }), null)
  assert.equal(rolesToGive(person('ines', 'Ines', [], { everyoneAgents: { finance: 'guest' } }), { gives: [finance], role: 'member' }), null)
})

test('the card says who is not in yet and why, and nothing when everybody is', async () => {
  const { joiningOf, notInCard } = await load()
  const [i, b] = joiningOf([ines, ben], agents, {})
  assert.equal(notInCard([{ ...i!, step: 'in' }, { ...b!, step: 'in' }], null), null)
  assert.deepEqual(notInCard([{ ...i!, failed: "Studio didn't answer." }, { ...b!, step: 'in' }], null), {
    title: "Ines isn't in the group yet",
    lines: ["Couldn't give Ines finance. Studio didn't answer."],
  })
  assert.deepEqual(notInCard([{ ...i!, step: 'add', failed: 'x' }, { ...b!, failed: 'Remove Grok first.' }], 'No.'), {
    title: "Ines and Ben aren't in the group yet",
    lines: ['Ines can use finance now, but couldn\'t join.', 'Remove Grok first.', "Couldn't make the invite link. No."],
  })
  assert.deepEqual(notInCard([], 'No.'), { title: "Couldn't make the invite link", lines: ['No.'] })
})

test('the name suggested from the agents never puts a person in it, and one agent is not just its own name', async () => {
  const { suggestedName } = await load()
  assert.equal(suggestedName(['finance']), 'finance group')
  assert.equal(suggestedName(['house', 'finance']), 'house, finance')
})

test('people the picker offers: nobody revoked, the ones seen last first', async () => {
  const { pickablePeople } = await load()
  const seen = (p: Person, at: number, connected = false): Person => ({ ...p, devices: [{ lastSeenAt: at, connected } as Person['devices'][number]] })
  const list = [seen(ben, 1), seen(ines, 5), person('rev', 'Rev', [], { revoked: true }), seen(person('now', 'Now', []), 0, true)]
  assert.deepEqual(pickablePeople(list).map((p) => p.personId), ['now', 'ines', 'ben'])
})

test('the captions: what someone gets, and the link', async () => {
  const { peopleNote, getsSentence, linkJoins } = await load()
  assert.equal(peopleNote([], agents, false), null)
  assert.equal(peopleNote([ines], agents, false), "Ines can then use finance in a 1:1 too. People see only what's said after joining. Every card comes to you.")
  assert.equal(peopleNote([], agents, true), 'You get a link to send once the group is made. It works once, for 7 days.')
  assert.equal(getsSentence('Ines Duarte', [finance]), 'Ines gets finance')
  assert.equal(getsSentence(null, agents), 'New person gets house and finance')
  assert.equal(linkJoins('Launch', agents), 'Whoever opens it joins Launch and gets house and finance.')
})
