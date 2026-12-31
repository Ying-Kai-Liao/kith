import assert from 'node:assert/strict'
import { test } from 'node:test'
import { guestPrompts } from './mac-role.ts'
import type { Entry } from './models.ts'
import { parsePeople } from './people.ts'
import { contactName, listedName, listedPersonName, lookupPerson, calledName, personName, readableName, sentenceName, withoutLeadingId, type PersonNames } from './person-name.ts'
import { accountsChoseLine } from './people-share.ts'
import { botRowLine } from './room-join.ts'
import { invitedRows, joinLines, ownerNameOf } from './room-people.ts'

const names = (known?: string): PersonNames => ({ known: () => known, owner: 'Rowan' })

test('the name looked up wins over the one on the line, so an old or cached line shows the current name', () => {
  assert.equal(personName('k1', 'Old label', names('Ada Whitlock')), 'Ada Whitlock')
  // A lookup that found no name must not hide the one that came with the line.
  assert.equal(personName('k1', 'Ada Whitlock', names('A guest')), 'Ada Whitlock')
  assert.equal(personName('k1', ' Ada Whitlock ', names()), 'Ada Whitlock')
  assert.equal(personName(null, undefined, names()), 'Rowan')
})

test('a person nobody can name is "A guest", never an id or an address', () => {
  for (const sent of [undefined, '  ', 'ada', 'guest-1a2b3c', 'p_9f2a', 'user_2abcDEF12345', 'ada@example.com']) assert.equal(personName('ada', sent, names()), 'A guest', String(sent))
  assert.equal(personName('k1', undefined, names('guest-1a2b3c')), 'A guest')
  // An older host: the id is sent as the name.
  assert.equal(personName('guest-1a2b3c', 'guest-1a2b3c', names()), 'A guest')
  assert.equal(readableName('guest-list keeper'), 'guest-list keeper')
})

test('an invited person looks a sender up by room key, the owner by person id', () => {
  const rooms = [{ members: [{ name: 'Rowan', owner: true, you: false }, { name: 'Ada Whitlock', owner: false, you: false, key: 'k1' }] }]
  assert.equal(lookupPerson(rooms, [], 'k1'), 'Ada Whitlock')
  assert.equal(lookupPerson([], [{ personId: 'guest-1a2b3c', name: 'Ines' }], 'guest-1a2b3c'), 'Ines')
  // A host from before keys: nothing matches and the line's own name stands.
  assert.equal(lookupPerson([{ members: [{ name: 'Ines', owner: false, you: false }] }], [], 'ines'), undefined)
})

test('the owner is never a guest, and a contact is never named from an email', () => {
  assert.equal(personName(null, undefined, { known: () => undefined, owner: ownerNameOf({ ownerName: 'A guest' }) }), 'The owner')
  assert.equal(ownerNameOf({ ownerName: 'Rowan' }), 'Rowan')
  const other = { userId: 'u', name: null, email: 'rowan@example.com' }
  // In a one-to-one chat they may be the owner, so they are never "A guest", whatever the cloud holds.
  assert.equal(contactName({ other }), 'No name yet')
  assert.equal(contactName({ other: { name: 'A guest' } }), 'No name yet')
  assert.equal(contactName({ other, endedBy: 'system' }), 'Deleted account')
  assert.equal(contactName({ other: { name: 'Ines' }, endedBy: 'system' }), 'Ines')
})

test('join lines, invite rows, bot rows and the home row use the same rule', () => {
  const entry = { seq: 1, kind: 'notice', data: { notice: 'personJoined', person: { id: 'guest-1a2b3c', name: 'guest-1a2b3c' } } }
  assert.equal(joinLines(entry, false)[0], 'A guest joined · sees messages from here')
  assert.equal(joinLines(entry, false, (id, sent) => personName(id, sent, names('Ines')))[0], 'Ines joined · sees messages from here')
  const invite = { inviteId: 'i', personId: 'guest-1a2b3c', agents: {}, createdAt: 1, expiresAt: 10, usedAt: null, revokedAt: null, rooms: [{ room: 'g', done: false }] }
  assert.equal(invitedRows([invite], [], 'g', [], 2)[0]!.name, 'A guest')
  assert.equal(botRowLine({ provider: 'grok', ownerPerson: 'k1', ownerName: null }).startsWith("A guest's bot"), true)
  assert.equal(withoutLeadingId('guest-1a2b3c: hi'), 'A guest: hi')
  assert.equal(withoutLeadingId('You: guest-1a2b3c'), 'You: guest-1a2b3c')
})

test('a card names who its run is for, and nobody for the owner\'s own run', () => {
  const card = (data: Entry['data']): Entry => ({ id: 'c', seq: 1, botId: 'other', threadId: null, rev: 1, kind: 'permission', turn: 1, data: { status: 'pending', approver: 'owner', ...data }, createdAt: 1, updatedAt: 0 })
  const who = (data: Entry['data'], known?: string) => guestPrompts(new Map([['other', [card(data)]]]), new Set(), true, () => known)[0]!.personName
  assert.equal(who({ person: 'guest-1a2b3c' }), 'A guest')
  assert.equal(who({ person: 'guest-1a2b3c', personName: 'guest-1a2b3c' }, 'Ines'), 'Ines')
  assert.equal(who({}), '')
})

test('the People list never shows an id, and says whether the typed name can be changed', () => {
  const [old, fresh, same] = parsePeople({ people: [{ personId: 'guest-1a2b3c', name: 'guest-1a2b3c' }, { personId: 'p', name: 'Ines Duarte', typedName: 'Neighbour' }, { personId: 'q', name: 'Ada', typedName: null }] })
  assert.equal(old!.name, 'A guest')
  assert.equal(old!.typedName, undefined)
  assert.equal(fresh!.typedName, 'Neighbour')
  assert.equal(same!.typedName, null)
})

test('a button or question says "this person" for someone with no name, capitalised where it starts a sentence', () => {
  assert.equal(calledName('A guest'), 'this person')
  assert.equal(calledName('Ines'), 'Ines')
  assert.equal(sentenceName(calledName('A guest')), 'This person')
  assert.equal(sentenceName('ines'), 'ines')
  assert.equal(accountsChoseLine(calledName('A guest'), 'Scout'), 'This person chose it for Scout')
})

test('a contact with no name is "No name yet" in a list and "this person" in a sentence', () => {
  assert.equal(listedName('A guest', { other: {} }), 'No name yet')
  assert.equal(listedName('A guest', { other: { name: 'Ines' } }), 'Ines')
  assert.equal(listedName('A guest', null), 'A guest', 'nobody\'s contact: the computer\'s word stands')
  assert.equal(listedName('Ben', { other: {} }), 'Ben')
  assert.equal(calledName('No name yet'), 'this person')
  assert.equal(calledName('Deleted account'), 'Deleted account')
})

test('the People card and the pages it opens name a listed person alike, from an ended contact too', () => {
  const contact = (name: string | null, live: boolean, endedBy?: string) => ({ other: { userId: 'u1', name }, live, endedBy })
  const nameless = { name: 'A guest', userId: 'u1' }
  assert.equal(listedPersonName(nameless, [contact(null, true)]), 'No name yet')
  assert.equal(listedPersonName(nameless, [contact('Ines', true)]), 'Ines')
  assert.equal(listedPersonName(nameless, [contact(null, false, 'me')]), 'No name yet')
  assert.equal(listedPersonName(nameless, [contact(null, false, 'system')]), 'Deleted account')
  // A live contact is preferred over an ended one, whatever the order.
  assert.equal(listedPersonName(nameless, [contact(null, false, 'system'), contact('Ines', true)]), 'Ines')
  // No contact of theirs: someone else's, none loaded, or a person with no account.
  assert.equal(listedPersonName(nameless, [{ other: { userId: 'u2', name: 'Ben' }, live: true }]), 'A guest')
  assert.equal(listedPersonName(nameless, []), 'A guest')
  assert.equal(listedPersonName({ name: 'A guest' }, [contact(null, true)]), 'A guest')
  assert.equal(listedPersonName({ name: 'Ben', userId: 'u1' }, [contact('Ines', true)]), 'Ben')
})
