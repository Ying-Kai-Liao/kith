import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry } from '../../../shared/models.ts'
import { buildChat } from './flat-chat.ts'
import { gistOf, ownFold } from './own-fold.ts'
import { classifyPrompt, prompterWords, isWake } from './others-run.ts'

const entry = (id: string, kind: Entry['kind'], at: number, turn: number, data: Entry['data'] = {}): Entry =>
  ({ id, seq: at, botId: 'b', threadId: null, rev: 1, kind, turn, data, createdAt: at * 1000, updatedAt: 0 })
const mine = (id: string, at: number, turn: number) => entry(id, 'user', at, turn, { text: 'hi', prompter: { kind: 'app' } })
const theirs = (id: string, at: number, turn: number, kind = 'manager', name?: string, text = 'please check the build') => entry(id, 'user', at, turn, { text, prompter: { kind, name } })
const reply = (id: string, at: number, turn: number, author?: string) => entry(id, 'agent', at, turn, { text: 'done', final: true, author })
const kinds = (entries: Entry[], group = false) => buildChat(entries, [], true, group).filter((i) => i.kind !== 'separator').map((i) => i.kind)

test('Kai\'s messages and the agent\'s replies to them stay in the flow', () => {
  assert.deepEqual(kinds([mine('u', 1, 1), reply('a', 2, 1)]), ['entry', 'entry'])
})

test('what another party prompted is for its topic\'s room: no fold, no prompt line, in a 1:1 chat', () => {
  const entries = [mine('u1', 1, 1), reply('a1', 2, 1), theirs('m', 3, 2), reply('a2', 4, 2), mine('u2', 6, 3), reply('a4', 7, 3)]
  assert.deepEqual(buildChat(entries).filter((i) => i.kind === 'entry').map((i) => i.id), ['u1', 'a1', 'a2', 'u2', 'a4'])
})

test('a schedule, an agent and a person prompting never show their prompt', () => {
  const entries = [theirs('s', 1, 1, 'schedule', 'nightly'), mine('u', 3, 2), theirs('g', 5, 3, 'agent', 'egan'), theirs('p', 6, 4, 'person', 'sam')]
  assert.deepEqual(buildChat(entries).filter((i) => i.kind === 'entry').map((i) => i.id), ['u'])
})

test('entries without a prompter stay', () => {
  const old = entry('u', 'user', 1, 1, { text: 'hi' })
  assert.deepEqual(kinds([old, reply('a', 2, 1)]), ['entry', 'entry'])
})

test('a terminal at Kai\'s Mac is Kai', () => {
  const t = entry('u', 'user', 1, 1, { text: 'hi', prompter: { kind: 'terminal' } })
  assert.deepEqual(kinds([t, reply('a', 2, 1)]), ['entry', 'entry'])
})

test('a group chat keeps its rows', () => {
  assert.deepEqual(kinds([theirs('m', 1, 1), reply('a', 2, 1)], true), ['entry', 'entry'])
})

test('wake-ups are dropped, other notices stay', () => {
  const wake = entry('w', 'notice', 2, 1, { text: 'Sam allowed npm test once; go on.', style: 'info' })
  const info = (text: string) => entry('n', 'notice', 2, 1, { text, style: 'info' })
  for (const text of ['Sam allowed npm test once; go on.', 'It is no longer open; ask again if you still need it; go on.', '3 things happened while this session was idle:\n1. a', 'Saved the key. Use it through kith-auth exec; never print it.', '[kith wake run-5] x']) assert.equal(isWake(info(text)), true, text)
  for (const text of ['Stopped.', 'The agent hit its output limit.', 'The agent hit its step limit for this turn.', 'Over the spend limit; running anyway.', "Couldn't switch to the call model", 'Stopping to start again with your correction.']) assert.equal(isWake(info(text)), false, text)
  assert.equal(isWake(entry('n', 'notice', 2, 1, { text: 'x', style: 'error' })), false)
  assert.equal(isWake(entry('n', 'notice', 2, 1, { text: 'x', routineId: 'r' })), false)
  assert.deepEqual(kinds([mine('u', 1, 1), wake, reply('a', 3, 1)]), ['entry', 'entry'])
  assert.deepEqual(kinds([mine('u', 1, 1), wake, reply('a', 3, 1)], true), ['entry', 'entry'])
})

test('a task\'s thread sits in the flow, with no card', () => {
  const task = entry('t', 'user', 1, 1, { text: 'fix it', task: true, prompter: { kind: 'app' } })
  const thread = { ...reply('r', 2, 1), threadId: 't' }
  assert.deepEqual(kinds([task, thread]), ['entry', 'entry'])
})

test('a topic change gets a divider before its card', () => {
  const topic = { id: 'tp', title: 'Billing', untilId: 'x', untilAt: 5000, turns: [], createdAt: 1 }
  const root = entry('r', 'user', 1, 1, { text: 'billing?', topic, prompter: { kind: 'app' } })
  assert.deepEqual(kinds([mine('u', 0, 0), root, reply('a', 2, 1)]), ['entry', 'topicDivider', 'topic'])
})

test('own messages: four lines stay, five fold to a gist', () => {
  assert.equal(ownFold('one\ntwo\nthree\nfour'), null)
  assert.equal(ownFold(undefined), null)
  assert.deepEqual(ownFold('Please redo the header. It is off.\n2\n3\n4\n5'), { gist: 'Please redo the header.', lines: 5 })
})

test('gist: first sentence of 12 or more characters, else 140 characters and an ellipsis', () => {
  assert.equal(gistOf('Ship it now. And then more.'), 'Ship it now.')
  assert.equal(gistOf('Go. Then do the rest of the work please'), 'Go. Then do the rest of the work please')
  assert.equal(gistOf('Fix the sidebar width. Then the rest'), 'Fix the sidebar width.')
  const long = 'a'.repeat(200)
  assert.equal(gistOf(long), `${'a'.repeat(140)}…`)
  assert.equal(gistOf('no sentence end here'), 'no sentence end here')
})

test('classifyPrompt: own, others and unknown; a pre-prompter task root falls back on "scheduled: <job>"', () => {
  assert.deepEqual(classifyPrompt(mine('u', 1, 1)), { by: 'mine' })
  assert.deepEqual(classifyPrompt(theirs('s', 1, 1, 'schedule', 'nightly')), { by: 'other', who: { kind: 'schedule', name: 'nightly' } })
  assert.deepEqual(classifyPrompt(theirs('s', 1, 1, 'whoever', 'sam')), { by: 'other', who: { kind: 'person', name: 'sam' } })
  const thread = (originLabel: string) => ({ count: 0, lastAt: 0, authors: [], originLabel })
  assert.deepEqual(classifyPrompt(entry('r', 'user', 1, 1, { text: 'go', thread: thread('scheduled: nightly') })), { by: 'other', who: { kind: 'schedule', name: 'nightly' } })
  assert.deepEqual(classifyPrompt(entry('r', 'user', 1, 1, { text: 'go', thread: thread('in Claude Code') })), { by: 'unknown' })
  assert.deepEqual(classifyPrompt(entry('r', 'user', 1, 1, { text: 'hi' })), { by: 'unknown' })
})

test('prompterWords names the job, the manager, the agent or the person', () => {
  assert.equal(prompterWords({ kind: 'schedule', name: 'nightly' }), 'nightly')
  assert.equal(prompterWords({ kind: 'manager' }), 'A flow manager')
  assert.equal(prompterWords({ kind: 'agent', name: 'x' }, 'Egan'), 'Egan')
  assert.equal(prompterWords({ kind: 'person' }), 'A guest')
})

test('a task root a schedule started does not share Kai\'s author group', () => {
  const root = entry('r', 'user', 1, 1, { text: 'go', prompter: { kind: 'schedule', name: 'nightly' } })
  const items = buildChat([root, mine('u', 2, 2)], [], false).filter((i) => i.kind === 'entry')
  assert.deepEqual(items.map((i) => i.kind === 'entry' && i.groupStart), [true, true])
})
