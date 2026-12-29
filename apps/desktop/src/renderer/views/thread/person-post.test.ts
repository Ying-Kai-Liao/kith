import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry } from '../../../shared/models.ts'
import { buildChat } from './flat-chat.ts'
import { answeredBy, personName, personPost, type PersonNames, type Viewer } from './person-post.ts'

const entry = (id: string, at: number, data: Entry['data']): Entry =>
  ({ id, seq: at, botId: 'g', threadId: null, rev: 1, kind: 'user', turn: 1, data, createdAt: at * 1000, updatedAt: 0 })

const OWNER: Viewer = { member: false, owner: true }
const MEMBER: Viewer = { member: true, owner: false }
const robin = { sender: { person: 'guest-1a2b3c', name: 'Robin Park' } }
/** As the owner is sent it: the host stamps who prompted. */
const stamped = { ...robin, prompter: { kind: 'person', name: 'guest-1a2b3c' } }

test('another person\'s post is theirs for the owner, with or without a prompter', () => {
  assert.deepEqual(personPost(entry('a', 1, { text: '@designer', ...stamped }), OWNER), { person: 'guest-1a2b3c' })
  assert.deepEqual(personPost(entry('b', 1, { text: 'hi', ...robin }), OWNER), { person: 'guest-1a2b3c' })
})

test('the owner\'s own lines, schedules, agents and outside bots are not a person\'s post', () => {
  for (const data of [
    { text: 'mine', prompter: { kind: 'app' } },
    { text: 'old' },
    { text: 'run', prompter: { kind: 'schedule', name: 'nightly' } },
    { text: 'ask', prompter: { kind: 'person', name: 'guest-1a2b3c' } },
    { text: 'bot', sender: { botId: 'grok', name: 'Grok' } },
  ]) assert.equal(personPost(entry('a', 1, data), OWNER), null, data.text)
})

test('an invited person has only their own on the right; the rest are the owner\'s or another person\'s', () => {
  assert.equal(personPost(entry('a', 1, { text: 'mine', clientNonce: 'n', ...robin }), MEMBER), null)
  assert.equal(personPost(entry('local-1', 1, { text: 'sending', clientNonce: 'n', status: 'sending' }), MEMBER), null)
  assert.deepEqual(personPost(entry('b', 1, robin), MEMBER), { person: 'guest-1a2b3c' })
  assert.deepEqual(personPost(entry('c', 1, { text: 'from the owner' }), MEMBER), { person: null })
})

test('outside a room an invited person\'s chat is all theirs', () => {
  assert.equal(personPost(entry('a', 1, robin), { member: false, owner: false }), null)
})

test('a name is the sent one, else the store\'s, else "A guest"; never the id', () => {
  const names = (known?: string): PersonNames => ({ known: () => known, owner: 'Sam' })
  assert.equal(personName('p1', ' Robin Park ', names('Other')), 'Robin Park')
  assert.equal(personName('p1', '  ', names('Robin')), 'Robin')
  assert.equal(personName('p1', 'p1', names('Robin')), 'Robin')
  assert.equal(personName('p1', undefined, names()), 'A guest')
  assert.equal(personName('p1', 'p1', names('p1')), 'A guest')
  assert.equal(personName(null, undefined, names()), 'Sam')
})

test('one person\'s run shows its head once; two people and the owner never share one', () => {
  const other = { sender: { person: 'guest-9', name: 'Ash' } }
  const heads = (entries: Entry[], viewer: Viewer) =>
    buildChat(entries, [], true, true, undefined, viewer).flatMap((i) => (i.kind === 'entry' ? [i.groupStart] : []))
  assert.deepEqual(heads([entry('a', 1, stamped), entry('b', 2, stamped), entry('c', 3, { text: 'x', ...other })], OWNER), [true, false, true])
  // An invited person is sent no prompter: the owner, two others and their own must still part.
  const seen = [
    entry('a', 1, { text: 'owner' }),
    entry('b', 2, robin),
    entry('c', 3, other),
    entry('d', 4, { text: 'me', clientNonce: 'n' }),
    entry('e', 5, { text: 'owner again' }),
  ]
  assert.deepEqual(heads(seen, MEMBER), [true, true, true, true, true])
  assert.deepEqual(heads([entry('a', 1, { text: 'one' }), entry('b', 2, { text: 'two' })], MEMBER), [true, false])
})

test('"Send again" takes the viewer\'s own last line, not one that came after from someone else', () => {
  const above = [entry('a', 1, { text: 'mine', clientNonce: 'n' }), entry('b', 2, { text: 'from the owner' }), entry('c', 3, robin)]
  assert.equal(answeredBy(above, true)?.id, 'a')
  assert.equal(answeredBy(above, false)?.id, 'b')
  assert.equal(answeredBy([entry('s', 1, { text: 'run', prompter: { kind: 'schedule', name: 'nightly' } })], false), undefined)
})
