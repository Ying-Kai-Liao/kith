import assert from 'node:assert/strict'
import { test } from 'node:test'
import { asksWaiting, buildAsks, pendingQuestions, type AsksComputer } from './asks.ts'
import { normalizeBot, type Bot, type Entry } from './models.ts'

const NOW = Date.parse('2026-10-24T12:00:00')
const min = (n: number) => NOW - n * 60_000

const entry = (id: string, botId: string, kind: Entry['kind'], data: Entry['data'], at: number, threadId: string | null = null): Entry =>
  ({ id, seq: 0, botId, threadId, rev: 1, kind, turn: 1, data, createdAt: at, updatedAt: at })
const task = (id: string, botId: string, text: string, at: number) => entry(id, botId, 'user', { text, task: true }, at)
const ask = (id: string, botId: string, at: number, threadId: string | null = null, extra: Entry['data'] = {}) =>
  entry(id, botId, 'permission', { status: 'pending', toolKind: 'execute', title: 'npm test', ...extra }, at, threadId)

const computer = (bots: Bot[], entries: Entry[], extra: Partial<AsksComputer> = {}): AsksComputer => ({
  id: 'mac',
  hostName: 'Mac mini',
  bots,
  entries: new Map(bots.map((b) => [b.id, entries.filter((e) => e.botId === b.id)])),
  ...extra,
})

test('questions waiting on you count, one per card, with the thread they sit in', () => {
  const designer = normalizeBot({ id: 'designer', name: 'designer', workingLanes: [{ chat: 'designer', thread: 't1' }] })
  const asks = buildAsks([computer([designer], [task('t1', 'designer', 'App direction', min(30)), ask('p1', 'designer', min(20), 't1'), ask('p2', 'designer', min(10), 't1')])])
  assert.equal(asksWaiting(asks), 2)
  assert.deepEqual(asks.needsYou.map((d) => [d.botName, d.threadTitle, d.question]), [
    ['designer', 'App direction', 'Wants to run a command'],
    ['designer', 'App direction', 'Wants to run a command'],
  ])
})

test("a guest card in the owner's own chat is not this account's question", () => {
  const bot = normalizeBot({ id: 'b', name: 'b' })
  const guest = ask('g', 'b', min(5), null, { approver: 'owner' })
  assert.equal(pendingQuestions([guest, ask('m', 'b', min(4))]), 1)
  assert.equal(buildAsks([computer([bot], [guest])]).needsYou.length, 0)
})

test('guest requests count and are marked as having no room to open', () => {
  const asks = buildAsks([computer([], [], { guestPrompts: [{ entryId: 'e', botId: 'x', personName: 'Mia', agent: 'coder', title: 'rm -rf build', options: [], createdAt: min(1), entry: ask('e', 'x', min(1)) }] })])
  assert.equal(asksWaiting(asks), 1)
  assert.equal(asks.needsYou[0].guest, true)
})

test('asks come oldest first, and an at-limit card carries its entry', () => {
  const bot = normalizeBot({ id: 'b', name: 'b' })
  const asks = buildAsks([computer([bot], [ask('late', 'b', min(1)), ask('early', 'b', min(9))])])
  assert.deepEqual(asks.needsYou.map((d) => d.id), ['mac/early', 'mac/late'])
  assert.equal(asks.needsYou[0].limit, undefined)
})
