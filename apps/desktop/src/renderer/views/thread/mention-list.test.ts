import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import type { Entry } from '../../../shared/models.ts'
import { matchesName, mentionChoices, mentionKey, mentionQuery, personMention, wakesAgent, type MentionPerson } from './mention-list.ts'

const entry = (kind: Entry['kind'], at: number, data: Entry['data']): Entry => ({ id: `e${at}`, botId: 'g', threadId: null, seq: at, rev: 1, kind, turn: 1, data, createdAt: at, updatedAt: at })
const person = (name: string, key: string | null, you = false, role = 'Invited by Rowan'): MentionPerson => ({ person: key, name, you, role })
const rowan = person('Rowan Pike', null, false, 'Owner')
const ines = person('Ines Duarte', 'p_ines', true)
const callum = person('Callum Bright', 'p_callum')
const agents = [{ id: 'designer', name: 'designer' }, { id: 'planner', name: 'planner' }]
const owner = { member: false, owner: true }
const member = { member: true, owner: false }
const names = (list: { name: string }[]) => list.map((c) => c.name)

test('whoever wrote last first, then the rest: people before agents, in members order', () => {
  const entries = [
    entry('user', 1, { text: 'a', sender: { person: 'p_callum' } }),
    entry('agent', 2, { text: 'b', author: 'planner' }),
    entry('user', 3, { text: 'c', sender: { person: 'p_ines' } }),
  ]
  const seen = mentionChoices({ people: [{ ...rowan, you: true }, { ...ines, you: false }, callum], agents, entries, viewer: owner, query: '' })
  assert.deepEqual(names(seen), ['Ines Duarte', 'planner', 'Callum Bright', 'designer'])
  const quiet = mentionChoices({ people: [rowan, ines, callum], agents, entries: [], viewer: member, query: '' })
  assert.deepEqual(names(quiet), ['Rowan Pike', 'Callum Bright', 'designer', 'planner'])
})

test('an invited person sees the owner by their lines, which carry no sender', () => {
  const entries = [entry('agent', 1, { text: 'b', author: 'designer' }), entry('user', 2, { text: 'from the owner' })]
  const seen = mentionChoices({ people: [rowan, ines, callum], agents, entries, viewer: member, query: '' })
  assert.deepEqual(names(seen), ['Rowan Pike', 'designer', 'Callum Bright', 'planner'])
})

test('never yourself, never someone without a name', () => {
  const people = [rowan, ines, person('A guest', 'p_x'), person('The owner', null, false, 'Owner')]
  assert.deepEqual(names(mentionChoices({ people, agents: [], entries: [], viewer: member, query: '' })), ['Rowan Pike'])
})

test('two people with one name are both listed, apart', () => {
  const twins = mentionChoices({ people: [person('Ines Duarte', 'p_1'), person('Ines Duarte', 'p_2')], agents: [], entries: [], viewer: owner, query: 'in' })
  assert.equal(new Set(twins.map((c) => c.id)).size, 2)
})

test('typing keeps the start of any part of a name, whatever the case and accents', () => {
  for (const query of ['', 'in', 'DU', 'Ines Du', 'duarte']) assert.ok(matchesName('Ines Duarte', query), query)
  for (const query of ['nes', 'uarte', 'x']) assert.ok(!matchesName('Ines Duarte', query), query)
  assert.ok(matchesName('Zoë Brontë', 'zoe') && matchesName('Zoe', 'zoë') && matchesName('Maximiliane von Hohenberg-Featherstone', 'feath'))
  assert.ok(matchesName('林書瑜', '林') && matchesName('林書瑜', '書瑜') && !matchesName('林書瑜', '书'))
  assert.ok(!matchesName('Ines Duarte', 'Ines Duarte '))
})

test('a pick writes "@Name ", and drops the "@" where it would start an agent', () => {
  assert.equal(personMention('Ines Duarte', ['designer']), '@Ines Duarte ')
  // The host matches an agent's full name, its name without spaces and its first word.
  assert.equal(personMention('Alex Chen', ['Alex']), 'Alex Chen ')
  assert.equal(personMention('Alex Chen', ['Alex Studio']), 'Alex Chen ')
  assert.ok(wakesAgent('DevOps', ['Dev Ops']))
  assert.ok(wakesAgent('林書瑜', ['林']))
  assert.ok(!wakesAgent('Alexandra Chen', ['Alex']))
  assert.ok(!wakesAgent('Chen Alex', ['Alex']))
})

test('arrows move, Return or Tab picks, Escape closes; the box keeps what it needs', () => {
  const at = (over = {}) => ({ index: 0, count: 3, query: 'i', atEnd: true, ...over })
  assert.deepEqual(mentionKey('ArrowDown', at()), { kind: 'move', index: 1 })
  assert.deepEqual(mentionKey('ArrowUp', at()), { kind: 'move', index: 2 })
  assert.deepEqual(mentionKey('ArrowRight', at({ index: 2 })), { kind: 'move', index: 0 })
  assert.equal(mentionKey('ArrowLeft', at()), null)
  assert.deepEqual(mentionKey('ArrowLeft', at({ index: 1 })), { kind: 'move', index: 0 })
  assert.equal(mentionKey('ArrowRight', at({ atEnd: false })), null)
  assert.deepEqual(mentionKey('Enter', at()), { kind: 'pick' })
  assert.deepEqual(mentionKey('Tab', at()), { kind: 'pick' })
  assert.equal(mentionKey('Enter', at({ query: 'Ines ' })), null)
  assert.deepEqual(mentionKey('Escape', at()), { kind: 'close' })
  assert.equal(mentionKey('Enter', at({ count: 0 })), null)
})

test('the cases for Chinese input both apps share', () => {
  const cases = JSON.parse(readFileSync(new URL('../../../shared/mention-cases.json', import.meta.url), 'utf8')) as { draft: string; names: string[]; query: string | null; matches: string[] }[]
  for (const c of cases) {
    const found = mentionQuery(c.draft)
    assert.equal(found?.query ?? null, c.query, c.draft)
    assert.deepEqual(found ? c.names.filter((n) => matchesName(n, found.query)) : [], c.matches, c.draft)
  }
})
