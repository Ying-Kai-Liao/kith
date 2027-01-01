// The web app is released before the hosts people run are updated, so what these views read must hold up on today's:
// no `nameView` marker, no join or leave lines for an invited person, no photos, sky or person keys, no agent ids.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry } from '../../../shared/models.ts'
import type { MyRoom } from '../../../shared/host-contract.gen.ts'
import { joinLines } from '../../../shared/room-people.ts'
import { bodyParts } from '../../lib/message-text.ts'
import { buildChat } from './flat-chat.ts'
import { mentionChoices, personMention, wakesAgent } from './mention-list.ts'
import { memberPeople } from './people/member-people.ts'

const room: Pick<MyRoom, 'ownerName' | 'members'> = {
  ownerName: 'Rowan Pike',
  members: [
    { name: 'Rowan Pike', owner: true, you: false },
    { name: 'Ines Duarte', owner: false, you: true },
    { name: 'Alex Chen', owner: false, you: false },
    // What a host from before names could put where a name belongs.
    { name: 'guest-1a2b3c', owner: false, you: false },
    { name: 'sam@example.com', owner: false, you: false },
    { name: '', owner: false, you: false },
  ],
}
const names = { known: () => undefined, owner: 'Rowan Pike' }
const agents = [{ id: 'Alex', name: 'Alex' }]
const entry = (id: string, at: number, kind: Entry['kind'], data: Entry['data']): Entry => ({ id, botId: 'g', threadId: null, seq: at, rev: 1, kind, turn: 1, data, createdAt: at * 1000, updatedAt: 0 })
const entries = [
  entry('u', 1, 'user', { text: 'from the owner' }),
  entry('p', 2, 'user', { text: 'hello', sender: { person: 'guest-1a2b3c', name: 'guest-1a2b3c' } }),
  entry('a', 3, 'agent', { text: 'hi', final: true, author: 'bot-alex' }),
]
const member = { member: true, owner: false }

test('an older host: no nameView, join lines, photos, sky or person keys', () => {
  const people = memberPeople(room, names)
  // Members keep the names they show today, and nobody has an empty one.
  assert.deepEqual(people.map((p) => p.name), ['Rowan Pike', 'Ines Duarte', 'Alex Chen', 'A guest', 'A guest', 'A guest'])

  const choices = mentionChoices({ people, agents, entries, viewer: member, query: '' })
  assert.deepEqual(choices.map((c) => c.name), ['Rowan Pike', 'Alex Chen', 'Alex'])
  assert.equal(new Set(choices.map((c) => c.id)).size, choices.length)

  // A pick is only words: it starts no agent on today's host, which matches names against the text.
  for (const choice of choices) {
    if (choice.kind !== 'person') continue
    const written = personMention(choice.name, agents.map((a) => a.name))
    assert.ok(!written.includes('@') || !wakesAgent(choice.name, agents.map((a) => a.name)), written)
    assert.deepEqual(bodyParts(written, people).filter((p) => p.href), [])
  }
  assert.equal(personMention('Alex Chen', ['Alex']), 'Alex Chen ')

  // The transcript draws every line, and no join or leave line is assumed.
  const rows = buildChat(entries, [], true, true, undefined, member).filter((i) => i.kind === 'entry')
  assert.deepEqual(rows.map((i) => i.id), ['u', 'p', 'a'])
  // An owner's old join line: the person as an id in the name's place, and no sky.
  const old = { seq: 1, kind: 'notice', data: { notice: 'personJoined', person: { id: 'guest-1a2b3c', name: 'guest-1a2b3c' } } }
  assert.deepEqual(joinLines(old, false), ['A guest joined · sees messages from here'])
  assert.deepEqual(memberPeople({ ownerName: null, members: null }, { known: () => undefined, owner: 'the owner' }).map((p) => p.name), ['The owner'])
})
