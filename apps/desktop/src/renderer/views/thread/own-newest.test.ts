import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry } from '../../../shared/models.ts'
import { buildChat } from './flat-chat.ts'
import { ownNewestId, type Viewer } from './person-post.ts'

const entry = (id: string, at: number, data: Entry['data'], kind: Entry['kind'] = 'user'): Entry =>
  ({ id, seq: at, botId: 'g', threadId: null, rev: 1, kind, turn: 1, data, createdAt: at * 1000, updatedAt: 0 })

const OWNER: Viewer = { member: false, owner: true }
const MEMBER: Viewer = { member: true, owner: false }
const robin = { person: 'guest-1a2b3c', name: 'Robin Park' }

/** What the transcript keys its "back to the newest" on: the id of the last row, when the viewer wrote it. */
const pulls = (entries: Entry[], viewer: Viewer, group = true) =>
  ownNewestId(buildChat(entries, [], true, group, undefined, viewer).at(-1), viewer)

const before = entry('a', 1, { text: 'earlier', final: true, author: 'pacer' }, 'agent')

test('no one else\'s line pulls a reader down', () => {
  const others: [string, Viewer, Entry['data'], Entry['kind']?][] = [
    ['another person, to the owner', OWNER, { text: 'hi', sender: robin, prompter: { kind: 'person', name: robin.person } }],
    ['another person, to an invited one', MEMBER, { text: 'hi', sender: robin }],
    ['the owner, to an invited person', MEMBER, { text: 'from the owner' }],
    ['an outside bot, to the owner', OWNER, { text: 'bot', sender: { botId: 'grok', name: 'Grok' } }],
    ['an outside bot, to an invited person', MEMBER, { text: 'bot', sender: { botId: 'grok', name: 'Grok' } }],
    ['a schedule', OWNER, { text: 'run', prompter: { kind: 'schedule', name: 'nightly' } }],
    ['an agent\'s prompt', OWNER, { text: 'ask', prompter: { kind: 'agent', name: 'coder' } }],
    ['someone joining, to an invited person', MEMBER, { notice: 'personJoined', person: { id: 'p_callum', name: 'Callum' } }, 'notice'],
    ['someone leaving, to an invited person', MEMBER, { notice: 'personLeft', person: { id: 'p_callum', name: 'Callum' } }, 'notice'],
    ['an agent\'s reply', OWNER, { text: 'done', final: true, author: 'pacer' }, 'agent'],
  ]
  for (const [who, viewer, data, kind] of others) assert.equal(pulls([before, entry('b', 2, data, kind)], viewer), null, who)
})

test('several lines from others in a row never pull', () => {
  const lines = [2, 3, 4].map((at) => entry(`b${at}`, at, { text: 'hi', sender: robin }))
  for (let n = 1; n <= lines.length; n++) assert.equal(pulls([before, ...lines.slice(0, n)], OWNER), null)
})

test('the owner\'s own message pulls, in a group and a one-to-one chat, as one row before and after the host\'s copy', () => {
  for (const group of [true, false]) {
    const local = entry('local-n', 2, { text: 'mine', status: 'sending', clientNonce: 'n' })
    const held = entry('e9', 2, { text: 'mine', status: 'sent', clientNonce: 'n', prompter: { kind: 'app' } })
    assert.equal(pulls([before, local], OWNER, group), 'user-n')
    assert.equal(pulls([before, held], OWNER, group), 'user-n')
  }
})

test('an invited person\'s own message pulls, before and after the host\'s copy, and in a chat of their own', () => {
  const local = entry('local-n', 2, { text: 'mine', status: 'sending', clientNonce: 'n' })
  const held = entry('e9', 2, { text: 'mine', status: 'sent', clientNonce: 'n', sender: robin })
  assert.equal(pulls([before, local], MEMBER), 'user-n')
  assert.equal(pulls([before, held], MEMBER), 'user-n')
  assert.equal(pulls([before, held], { member: false, owner: false }, false), 'user-n')
})

test('the owner\'s message from another device, or from a host that stamps no sender, pulls as before', () => {
  assert.equal(pulls([before, entry('b', 2, { text: 'from the phone', clientNonce: 'p', prompter: { kind: 'app' } })], OWNER), 'user-p')
  assert.equal(pulls([before, entry('c', 2, { text: 'old' })], OWNER, false), 'c')
})
