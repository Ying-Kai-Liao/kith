import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry } from '../../../shared/models.ts'
import { buildChat } from './flat-chat.ts'
import { parseConversation } from '../../../shared/conversation.ts'

const entry = (id: string, kind: Entry['kind'], at: number, data: Entry['data'] = {}, threadId: string | null = null, rev = 1): Entry =>
  ({ id, seq: at, botId: 'b', threadId, rev, kind, turn: 1, data, createdAt: at * 1000, updatedAt: 0 })

const ids = (entries: Entry[]) => buildChat(entries).filter((i) => i.kind !== 'separator').map((i) => i.id)

test('a task\'s thread sits in the flow with other threads, in time order, without tool rows', () => {
  const entries = [
    entry('task', 'user', 1, { text: 'fix it', task: true }),
    entry('chat', 'user', 3, { text: 'meanwhile' }),
    entry('r1', 'agent', 2, { text: 'on it', final: true }, 'task'),
    entry('t1', 'tool', 2.5, { title: 'ls' }, 'task'),
    entry('r2', 'agent', 4, { text: 'done', final: true }, 'task'),
    entry('old', 'agent', 5, { text: 'in an old thread', final: true }, 'chat'),
  ]
  assert.deepEqual(ids(entries), ['task', 'r1', 'chat', 'r2', 'old'])
})

test('an entry in the chat and in a thread fetch shows once, the newer revision', () => {
  const a = entry('a', 'agent', 1, { text: 'old', final: true }, 'task', 1)
  const b = { ...a, rev: 2, data: { text: 'new', final: true } }
  const items = buildChat([a, b, entry('u1', 'user', 2, { clientNonce: 'n' }), entry('u1', 'user', 2, { clientNonce: 'n' })])
  const shown = items.filter((i) => i.kind === 'entry')
  assert.deepEqual(shown.map((i) => i.id), ['a', 'user-n'])
  assert.equal(shown[0]!.kind === 'entry' && shown[0]!.entry.data.text, 'new')
})

test('tool calls make no item', () => {
  const tools = Array.from({ length: 7 }, (_, i) => entry(`t${i}`, 'tool', 2 + i, {}, 'task'))
  const items = buildChat([entry('u', 'user', 1, { text: 'go' }), ...tools, entry('a', 'agent', 20, { final: true, text: 'done' })])
  assert.deepEqual(items.filter((i) => i.kind !== 'separator').map((i) => i.kind), ['entry', 'entry'])
  assert.deepEqual(buildChat([entry('t', 'tool', 1, {})]), [])
})

test('thinking and unfinished replies stay out; tool calls between replies leave them one group', () => {
  const items = buildChat([
    entry('a1', 'agent', 1, { final: true, author: 'x' }),
    entry('th', 'thought', 2),
    entry('p', 'agent', 3, { text: 'partial' }),
    entry('t', 'tool', 4),
    entry('a2', 'agent', 5, { final: true, author: 'x' }),
  ])
  assert.deepEqual(items.filter((i) => i.kind !== 'separator').map((i) => i.id), ['a1', 'a2'])
  assert.deepEqual(items.filter((i) => i.kind === 'entry').map((i) => i.kind === 'entry' && i.groupStart), [true, false])
})

test('author grouping and time separators', () => {
  const items = buildChat([entry('u1', 'user', 1), entry('u2', 'user', 2), entry('a', 'agent', 3, { final: true, author: 'x' }), entry('late', 'user', 10_000)])
  assert.deepEqual(items.map((i) => i.kind === 'separator' ? 'sep' : i.id), ['sep', 'u1', 'u2', 'a', 'sep', 'late'])
  assert.deepEqual(items.filter((i) => i.kind === 'entry').map((i) => i.kind === 'entry' && i.groupStart), [true, false, true, true])
})

test('tool calls do not stand in for a gap of over an hour', () => {
  const items = buildChat([entry('a', 'agent', 1, { final: true, author: 'x' }), entry('t', 'tool', 2), entry('b', 'agent', 20_000, { final: true, author: 'x' })])
  assert.deepEqual(items.map((i) => (i.kind === 'separator' ? 'sep' : i.id)), ['sep', 'a', 'sep', 'b'])
})

const ended = (over: Record<string, unknown>) => parseConversation({ conversation: 'c1', chat: 'g', budget: 10, left: 4, state: 'ended', endedWhy: 'quiet', opening: 'u', ...over })!

test('a run\'s end line goes after its last reply, not after a late one', () => {
  const entries = [
    entry('u', 'user', 1, { text: 'go' }),
    entry('a', 'agent', 2, { final: true, author: 'x', conversation: 'c1' }),
    entry('b', 'agent', 3, { final: true, author: 'y', conversation: 'c1' }),
    entry('l', 'agent', 4, { final: true, author: 'x', conversation: 'c1', late: true, lateWhy: 'ended' }),
  ]
  const items = buildChat(entries, [ended({})])
  assert.deepEqual(items.filter((i) => i.kind !== 'separator').map((i) => i.id), ['u', 'a', 'b', 'end-c1', 'l'])
  const line = items.find((i) => i.kind === 'ending')
  assert.equal(line?.kind === 'ending' && line.text, 'Worked it out · 6 of 10 turns')
})

test('a run nobody answered ends after the message that opened it, and one that isn\'t loaded has no line', () => {
  const items = buildChat([entry('u', 'user', 1, { text: 'go' })], [ended({ endedWhy: 'stopped', state: 'stopped' })])
  assert.deepEqual(items.filter((i) => i.kind !== 'separator').map((i) => i.id), ['u', 'end-c1'])
  assert.deepEqual(buildChat([entry('x', 'user', 1)], [ended({ opening: 'gone' })]).map((i) => i.id).filter((id) => id.startsWith('end')), [])
})

test('a topic folds its run into one card at its root, and the room goes on after it', () => {
  const topic = { id: 't', title: 'Draft card', untilId: 'c', untilAt: 4000, turns: [], createdAt: 1000 }
  const entries = [
    entry('a', 'user', 0.5, { text: 'before' }),
    entry('root', 'user', 1, { text: 'How risky?', topic }),
    entry('tool', 'tool', 2, {}),
    entry('b', 'agent', 3, { text: 'Safe enough.', final: true }),
    entry('c', 'user', 4, { text: 'ok' }),
    entry('after', 'agent', 5, { text: 'later', final: true }),
  ]
  const items = buildChat(entries).filter((i) => i.kind !== 'separator')
  assert.deepEqual(items.map((i) => i.id), ['a', 'topicline-root', 'topic-root', 'after'])
  const card = items[2]!
  assert.equal(card.kind === 'topic' && card.entries.length, 4)
  assert.deepEqual(card.kind === 'topic' && card.inner.map((i) => i.id), ['root', 'b', 'c'])
})

test('a topic whose root is not loaded leaves its rows in the room', () => {
  assert.deepEqual(ids([entry('b', 'agent', 3, { text: 'x', final: true }), entry('c', 'user', 4, { text: 'y' })]), ['b', 'c'])
})

const asideEntry = (id: string, at: number): Entry => ({ ...entry(id, 'agent', at, { final: true, text: 'x' }), aside: true })

test('aside entries never show in the main chat, live events included; entries without the flag are not aside', () => {
  const live = [entry('u', 'user', 1, { text: 'hi' }), asideEntry('routine', 2), entry('a', 'agent', 3, { final: true, text: 'hello' })]
  assert.deepEqual(ids(live), ['u', 'a'])
  assert.deepEqual(ids([{ ...entry('n', 'agent', 1, { final: true, text: 'x' }), aside: null }]), ['n'])
})

test('a topic divider stands where the topic changes, titled from the owner\'s Work', () => {
  const inTopic = (id: string, at: number, topicId: string): Entry => ({ ...entry(id, 'agent', at, { final: true, text: id }), topicId })
  const entries = [entry('u', 'user', 1, { text: 'hi' }), inTopic('t1', 2, 'tp1'), inTopic('t2', 3, 'tp1'), inTopic('t3', 4, 'tp2')]
  const items = buildChat(entries, [], true, false, (id) => (id === 'tp1' ? 'Nightly digest' : undefined)).filter((i) => i.kind !== 'separator')
  assert.deepEqual(items.map((i) => (i.kind === 'topicDivider' ? `${i.topic.id}:${i.topic.title}:${i.room}` : i.id)), ['u', 'tp1:Nightly digest:true', 't1', 't2', 'tp2:Chat:true', 't3'])
})

test('an old routine result line with no topic gets no divider', () => {
  assert.deepEqual(buildChat([entry('a', 'agent', 1, { final: true, text: 'digest' })]).filter((i) => i.kind === 'topicDivider'), [])
})

test('a group with people starts a new run after five minutes, a join line or another author', () => {
  const said = (id: string, at: number, person: string): Entry => entry(id, 'user', at, { text: id, sender: { person, personName: person } as never })
  const join = entry('j', 'notice', 1100, { notice: 'personJoined' } as never)
  const lines = [said('a', 1000, 'x'), said('b', 1060, 'x'), said('c', 1090, 'y'), join, said('d', 1110, 'y'), said('e', 1500, 'y')]
  const starts = buildChat(lines, [], true, true).flatMap((i) => (i.kind === 'entry' && i.entry.kind === 'user' ? [[i.entry.id, i.groupStart]] : []))
  assert.deepEqual(starts, [['a', true], ['b', false], ['c', true], ['d', true], ['e', true]])
})

test('with people, a card runs on from its own agent\'s message and no other', () => {
  const at = (items: ReturnType<typeof buildChat>) => items.flatMap((i) => (i.kind === 'entry' ? [`${i.id}:${i.groupStart}`] : []))
  const entries = [
    entry('p', 'user', 1, { text: 'hi', sender: { person: 'p_ines' } }),
    entry('a1', 'agent', 2, { text: 'Breakfast leads now.', final: true, author: 'designer' }),
    entry('card', 'permission', 3, { title: 'Which paper?', author: 'designer' }),
    entry('a2', 'agent', 4, { text: 'Done.', final: true, author: 'designer' }),
    entry('plan', 'notice', 5, { author: 'planner', richCard: { type: 'plan', v: 1 } }),
  ]
  assert.deepEqual(at(buildChat(entries, [], true, true)), ['p:true', 'a1:true', 'card:false', 'a2:false', 'plan:true'])
  // Without people a card breaks the run, as before.
  assert.deepEqual(at(buildChat(entries.slice(1), [], true, true)), ['a1:true', 'card:true', 'a2:true', 'plan:true'])
})

test('a join or leave line starts the next message\'s run again, for an invited person too', () => {
  const entries = [
    entry('a1', 'agent', 1, { text: 'one', final: true, author: 'designer' }),
    entry('left', 'notice', 2, { notice: 'personLeft', person: { id: 'p_callum', name: 'Callum' }, text: 'Callum left' }),
    entry('a2', 'agent', 3, { text: 'two', final: true, author: 'designer' }),
  ]
  const items = buildChat(entries, [], true, true, undefined, { member: true, owner: false }).filter((i) => i.kind === 'entry')
  assert.deepEqual(items.map((i) => i.kind === 'entry' && i.groupStart), [true, true, true])
})
