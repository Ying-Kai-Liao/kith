import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry } from '../../../shared/models.ts'
import { buildChat } from './flat-chat.ts'
import { gistOf, ownFold } from './own-fold.ts'
import { classifyPrompt, prompterWords, isWake, lineCopy, listOf, summarize, type OthersRun, type Who } from './others-run.ts'

const entry = (id: string, kind: Entry['kind'], at: number, turn: number, data: Entry['data'] = {}): Entry =>
  ({ id, seq: at, botId: 'b', threadId: null, rev: 1, kind, turn, data, createdAt: at * 1000, updatedAt: 0 })
const mine = (id: string, at: number, turn: number) => entry(id, 'user', at, turn, { text: 'hi', prompter: { kind: 'app' } })
const theirs = (id: string, at: number, turn: number, kind = 'manager', name?: string, text = 'please check the build') => entry(id, 'user', at, turn, { text, prompter: { kind, name } })
const reply = (id: string, at: number, turn: number, author?: string) => entry(id, 'agent', at, turn, { text: 'done', final: true, author })
const kinds = (entries: Entry[], group = false) => buildChat(entries, [], true, group).filter((i) => i.kind !== 'separator').map((i) => i.kind)

test('Kai\'s messages and the agent\'s replies to them stay in the flow', () => {
  assert.deepEqual(kinds([mine('u', 1, 1), reply('a', 2, 1)]), ['entry', 'entry'])
})

test('what another party prompted, and the replies to it, fold into one line', () => {
  const items = buildChat([mine('u1', 1, 1), reply('a1', 2, 1), theirs('m', 3, 2), reply('a2', 4, 2), reply('a3', 5, 2), mine('u2', 6, 3), reply('a4', 7, 3)])
  const shown = items.filter((i) => i.kind !== 'separator')
  assert.deepEqual(shown.map((i) => i.kind), ['entry', 'entry', 'others', 'entry', 'entry'])
  const run = shown[2]!
  assert.ok(run.kind === 'others')
  assert.deepEqual(run.inner.map((i) => i.id), ['m', 'a2', 'a3'])
  assert.deepEqual(run.inner.map((i) => i.kind === 'entry' && i.prompt === true), [true, false, false])
})

test('two runs separated by Kai are two lines; a schedule, an agent and a person all fold', () => {
  const entries = [theirs('s', 1, 1, 'schedule', 'nightly'), reply('a1', 2, 1), mine('u', 3, 2), reply('a2', 4, 2), theirs('g', 5, 3, 'agent', 'egan'), theirs('p', 6, 4, 'person', 'sam'), reply('a3', 7, 4)]
  assert.deepEqual(kinds(entries), ['others', 'entry', 'entry', 'others'])
})

test('entries without a prompter never fold', () => {
  const old = entry('u', 'user', 1, 1, { text: 'hi' })
  assert.deepEqual(kinds([old, reply('a', 2, 1)]), ['entry', 'entry'])
})

test('a terminal at Kai\'s Mac is Kai: it does not fold', () => {
  const t = entry('u', 'user', 1, 1, { text: 'hi', prompter: { kind: 'terminal' } })
  assert.deepEqual(kinds([t, reply('a', 2, 1)]), ['entry', 'entry'])
})

test('bot-to-bot exchanges join the run', () => {
  const x = entry('x', 'notice', 2, 0, { text: 'Messaged Owen', status: 'completed', botMessage: { sourceBotId: 'b', targetBotId: 'owen', text: 'Look at the login bug. Then reply.' } })
  const items = buildChat([theirs('m', 1, 1), x, reply('a', 3, 1)]).filter((i) => i.kind !== 'separator')
  assert.deepEqual(items.map((i) => i.kind), ['others'])
})

test('a pending ask, an error and an unanswered reply stay out of the fold, under its line', () => {
  const ask = entry('ask', 'permission', 3, 2, { status: 'pending', title: 'npm test' })
  const err = entry('err', 'notice', 4, 2, { text: 'It broke', style: 'error' })
  const failed = entry('f', 'agent', 5, 2, { text: 'could not answer', final: true, unanswered: true })
  const items = buildChat([theirs('m', 1, 2), reply('a', 2, 2), ask, err, failed, mine('u', 6, 3)]).filter((i) => i.kind !== 'separator')
  assert.deepEqual(items.map((i) => i.kind), ['others', 'entry'])
  const run = items[0]!
  assert.ok(run.kind === 'others')
  assert.deepEqual(run.inner.map((i) => i.id), ['m', 'a'])
  assert.deepEqual(run.needs.map((i) => i.id), ['ask', 'err', 'f'])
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

test('a task\'s first message and a topic root keep their place', () => {
  const task = entry('t', 'user', 1, 1, { text: 'fix it', task: true, prompter: { kind: 'manager' } })
  const thread = { ...reply('r', 2, 1), threadId: 't' }
  assert.deepEqual(kinds([task, thread]), ['task'])
})

test('a topic change gets a divider before its card', () => {
  const topic = { id: 'tp', title: 'Billing', untilId: 'x', untilAt: 5000, turns: [], createdAt: 1 }
  const root = entry('r', 'user', 1, 1, { text: 'billing?', topic, prompter: { kind: 'app' } })
  assert.deepEqual(kinds([mine('u', 0, 0), root, reply('a', 2, 1)]), ['entry', 'topicDivider', 'topic'])
})

const run = (extra: Entry[]): OthersRun => {
  const items = buildChat(extra)
  const o = items.find((i) => i.kind === 'others')
  assert.ok(o && o.kind === 'others')
  return o.run
}
const name = (w: Who) => ({ manager: 'Claude', schedule: 'Nightly', agent: w.name ?? '?', person: 'Sam', bot: w.name ?? '?' })[w.kind]

test('the line: who (two, then +N), replies and topics', () => {
  const r = run([
    theirs('m', 1, 1, 'manager', undefined, 'Fix the login bug'),
    reply('a1', 2, 1, 'egan'),
    theirs('s', 3, 2, 'schedule', 'n', 'Nightly digest of the board'),
    reply('a2', 4, 2, 'owen'),
    theirs('g', 5, 3, 'agent', 'sam', 'Update the docs'),
    reply('a3', 6, 3, 'owen'),
  ])
  const s = summarize(r)
  assert.equal(s.replies, 3)
  assert.equal(s.face, 'owen')
  assert.deepEqual(lineCopy(s, name), { lead: 'Worked with Claude, Nightly +1', rest: '3 replies · Fix the login bug, Nightly digest of the board +1' })
})

test('the line with one reply, none, and a long topic', () => {
  const one = lineCopy(summarize(run([theirs('m', 1, 1, 'manager', undefined, 'A'), reply('a', 2, 1)])), name)
  assert.deepEqual(one, { lead: 'Worked with Claude', rest: '1 reply · A' })
  const none = lineCopy(summarize(run([theirs('m', 1, 1, 'manager', undefined, 'x'.repeat(80))])), name)
  assert.equal(none.rest, `no replies yet · ${'x'.repeat(35)}…`)
})

test('listOf: two then +N', () => {
  assert.equal(listOf(['a']), 'a')
  assert.equal(listOf(['a', 'b']), 'a, b')
  assert.equal(listOf(['a', 'b', 'c', 'd']), 'a, b +2')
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
