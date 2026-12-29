import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry } from '../../../shared/models.ts'
import { buildRoom, escapeBlocked, isBackKey, LONG_LINES, roomAgents, roomNav, sendFrom } from './room-model.ts'

const entry = (id: string, kind: Entry['kind'], at: number, data: Entry['data'] = {}, botId = 'egan', threadId: string | null = 'r1'): Entry =>
  ({ id, seq: at, botId, threadId, rev: 1, kind, turn: 1, data, createdAt: at * 1000, updatedAt: 0 })
const brief = (id: string, at: number, text = 'Fix the login bug') => entry(id, 'user', at, { text, prompter: { kind: 'manager' } })
const said = (id: string, at: number, author: string, text = 'ok') => entry(id, 'agent', at, { text, final: true, author }, author)

test('the manager\'s brief is a PromptLine; one agent\'s consecutive replies share one face, name and time', () => {
  const rows = buildRoom([brief('b', 1), said('a1', 2, 'egan'), said('a2', 3, 'egan'), said('a3', 4, 'owen')])
  assert.deepEqual(rows.map((r) => r.kind), ['day', 'prompt', 'group', 'group'])
  const group = rows[2]!
  assert.ok(group.kind === 'group')
  assert.deepEqual(group.messages.map((m) => m.id), ['a1', 'a2'])
  assert.equal(group.at, 2000, 'the time is the first message\'s, shown once')
})

test('a reply to another agent reads "→ @to"; a reply to Kai or a manager has none', () => {
  const ask = entry('ask', 'user', 1, { text: 'Can you review?', sender: { botId: 'owen' } })
  const rows = buildRoom([ask, said('r', 2, 'egan'), brief('b', 3), said('r2', 4, 'egan')])
  const groups = rows.filter((r) => r.kind === 'group')
  assert.deepEqual(groups.map((g) => g.kind === 'group' && g.to), ['owen', null])
})

test('an agent-to-agent exchange shows both its messages with the sender and the target', () => {
  const x = entry('x', 'notice', 1, { text: 'Messaged Owen', status: 'completed', botMessage: { sourceBotId: 'egan', targetBotId: 'owen', text: 'Look at this', reply: 'Done' } })
  const groups = buildRoom([x]).filter((r) => r.kind === 'group')
  assert.deepEqual(groups.map((g) => g.kind === 'group' && [g.author, g.to]), [['egan', 'owen'], ['owen', 'egan']])
})

test('a long reply reads as a summary and "more · N lines"; a short one whole', () => {
  const long = Array.from({ length: LONG_LINES + 2 }, (_, i) => `Line ${i + 1}.`).join('\n')
  const g = buildRoom([said('a', 1, 'egan', long), said('b', 2, 'owen', 'short')]).filter((r) => r.kind === 'group')
  assert.ok(g[0]!.kind === 'group' && g[1]!.kind === 'group')
  assert.deepEqual([g[0]!.messages[0]!.gist, g[0]!.messages[0]!.lines], ['Line 1.', LONG_LINES + 2])
  assert.equal(g[1]!.messages[0]!.gist, null)
})

test('a day divider starts each day, and "Earlier · N more" stands for what the page leaves out', () => {
  const day = 86_400
  const rows = buildRoom([said('a', 1, 'egan'), said('b', 2, 'egan'), said('c', day + 5, 'egan')], 2)
  assert.deepEqual(rows.map((r) => r.kind), ['earlier', 'day', 'group', 'day', 'group'])
  assert.equal(rows[0]!.kind === 'earlier' && rows[0]!.more, 1)
})

test('tool calls and notices without text stay out; Kai\'s own lines are rows of his', () => {
  const rows = buildRoom([entry('t', 'tool', 1, {}), entry('u', 'user', 2, { text: 'thanks', prompter: { kind: 'app' } })])
  assert.deepEqual(rows.map((r) => r.kind), ['day', 'kai'])
})

test('the box tags the agent who spoke last, the room\'s agents first; a room of one-shot asks tags the asked agent', () => {
  assert.deepEqual(roomAgents([said('a', 1, 'egan'), said('b', 2, 'owen'), said('c', 3, 'egan')]), ['egan', 'owen'])
  assert.deepEqual(roomAgents([brief('b', 1)]), ['egan'])
})

test('a send from the room starts from a thread the room shows: the tagged agent\'s newest, else any', () => {
  const entries = [entry('a', 'agent', 1, { text: 'x', author: 'egan' }, 'egan', 'r1'), entry('b', 'agent', 2, { text: 'y', author: 'owen' }, 'owen', 'r2')]
  assert.deepEqual(sendFrom(entries, 'egan'), { botId: 'egan', rootId: 'r1' })
  assert.deepEqual(sendFrom(entries, 'sam'), { botId: 'owen', rootId: 'r2' })
  assert.deepEqual(sendFrom([entry('root', 'user', 1, { text: 'ask' }, 'egan', null)], 'egan'), { botId: 'egan', rootId: 'root' })
  assert.equal(sendFrom([], 'egan'), null)
})

test('a room opens over the chat; Back, Escape and picking the same chat again return to the chat', () => {
  assert.equal(roomNav(null, { kind: 'open', topic: 't1' }), 't1')
  assert.equal(roomNav('t1', { kind: 'open', topic: 't2' }), 't2')
  assert.equal(roomNav('t1', { kind: 'back' }), null)
  // Double Back, or Back after Escape, stays on the chat.
  assert.equal(roomNav(roomNav('t1', { kind: 'back' }), { kind: 'back' }), null)
  assert.equal(roomNav('t1', { kind: 'escape', blocked: false }), null)
  assert.equal(roomNav(null, { kind: 'escape', blocked: false }), null)
  assert.equal(roomNav('t1', { kind: 'reselect' }), null)
})

test('Escape with a sheet, menu or dialog open, a held key or a handled key leaves the room open', () => {
  const key = { defaultPrevented: false, repeat: false, isComposing: false }
  assert.equal(escapeBlocked(key, false), false)
  assert.equal(escapeBlocked(key, true), true)
  assert.equal(escapeBlocked({ ...key, defaultPrevented: true }, false), true)
  assert.equal(escapeBlocked({ ...key, repeat: true }, false), true)
  assert.equal(escapeBlocked({ ...key, isComposing: true }, false), true)
  assert.equal(roomNav('t1', { kind: 'escape', blocked: escapeBlocked(key, true) }), 't1')
})

test('Escape and Cmd+[ are Back; a bare [ is not', () => {
  assert.equal(isBackKey({ key: 'Escape', metaKey: false }), true)
  assert.equal(isBackKey({ key: '[', metaKey: true }), true)
  assert.equal(isBackKey({ key: '[', metaKey: false }), false)
})

test('working steps stay out: two agents replying at once give only the finals, in time order, one agent\'s in one group', () => {
  const step = (id: string, at: number, author: string, final?: boolean) => entry(id, 'agent', at, { text: 'working', author, final }, author)
  const rows = buildRoom([
    step('s1', 1, 'egan', false), said('a1', 2, 'egan'), step('s2', 3, 'owen', false),
    // Old data has no `final` on an interim line.
    step('s3', 4, 'owen'), said('a2', 5, 'egan'), step('s4', 6, 'egan', false), said('o1', 7, 'owen'), step('s5', 8, 'egan', false),
  ], 3)
  assert.deepEqual(rows.map((r) => r.kind), ['day', 'group', 'group'], 'no "Earlier": the page counts only what shows')
  assert.deepEqual(rows.flatMap((r) => r.kind === 'group' ? [[r.author, r.messages.map((m) => m.id)]] : []), [['egan', ['a1', 'a2']], ['owen', ['o1']]])
  assert.deepEqual(buildRoom([step('s', 1, 'egan', false)]), [], 'a topic of steps only has nothing to show')
})

test('unanswered runs and wake-ups stay out', () => {
  const unanswered = entry('n', 'agent', 1, { text: 'x', final: true, unanswered: true, author: 'egan' })
  const wake = entry('w', 'notice', 2, { text: '2 things happened while this session was idle: go on.', style: 'info' })
  assert.deepEqual(buildRoom([unanswered, wake]), [])
})

const photo = [{ id: 'f1', name: 'photo-1.jpg', size: 367588 }]

test('another person\'s post is a row of its own with what they sent; one run shows their name once', () => {
  const robin = (id: string, at: number, text: string) =>
    entry(id, 'user', at, { text, attachments: photo, sender: { person: 'guest-1', name: 'Robin Park' }, prompter: { kind: 'person', name: 'guest-1' } })
  const rows = buildRoom([robin('a', 1, '@designer'), robin('b', 2, '')]).filter((r) => r.kind === 'person')
  assert.deepEqual(rows.map((r) => r.kind === 'person' && [r.id, r.person, r.head, r.entry.data.attachments?.length]), [['a', 'guest-1', true, 1], ['b', 'guest-1', false, 1]])
})

test('a photo-only message of your own or a prompt keeps its attachments', () => {
  const rows = buildRoom([entry('k', 'user', 1, { attachments: photo }), entry('p', 'user', 2, { attachments: photo, prompter: { kind: 'manager' } })])
  assert.deepEqual(rows.flatMap((r) => (r.kind === 'kai' || r.kind === 'prompt' ? [[r.kind, r.attachments?.[0]?.id]] : [])), [['kai', 'f1'], ['prompt', 'f1']])
})
