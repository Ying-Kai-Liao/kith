import assert from 'node:assert/strict'
import { test } from 'node:test'
import { clock, groupFollowUps, PendingCancels, stateLine, tileLabel, withoutFollowUps, type Scheduler } from './follow-ups.ts'
import { parseFollowUp, parseKithInfo } from './kith-info.ts'

const fu = (over: Record<string, unknown>) => parseFollowUp({ id: 'f', jobId: 'fu-f', reason: 'check the backup', at: 1_000, ...over })!
const at = (h: number, m: number, day = 8) => new Date(2026, 11, day, h, m).getTime()

test('a followUp parses, and a host that does not send the fields gives none', () => {
  const info = parseKithInfo({
    agent: 'ada',
    schedules: [
      { id: 'fu-1', task: 't', followUp: { id: 'a', jobId: 'fu-1', state: 'coming', reason: 'x', at: 5, source: { chat: 'b1', thread: null, entry: 'e9' }, quote: 'q', ownerRequested: true } },
      { id: 'morning', task: 't' },
    ],
    followUpsEnded: [{ id: 'z', state: 'fired', endedAt: 9, reply: { chat: 'b1', entry: 'r' }, notify: { kind: 'silent', countToday: 4 } }, { nope: 1 }],
  })!
  assert.equal(info.schedules[0].followUp?.source?.entry, 'e9')
  assert.equal(info.schedules[0].followUp?.ownerRequested, true)
  assert.equal(info.schedules[1].followUp, null)
  assert.equal(info.followUpsEnded.length, 1)
  assert.equal(info.followUpsEnded[0].reply?.entry, 'r')
  assert.equal(info.followUpsEnded[0].notify?.kind, 'silent')
  assert.deepEqual(parseKithInfo({ agent: 'ada' })!.followUpsEnded, [])
  assert.equal(parseFollowUp({ id: 'x', state: 'weird', notify: { kind: 'mystery' } })!.state, 'coming')
  assert.equal(parseFollowUp({ id: 'x', notify: { kind: 'mystery' } })!.notify, null)
})

test('coming rows sort by time, ended rows go under earlier today, and follow-ups leave the plain routines', () => {
  const jobs = [
    { id: 'j1', botId: 'b1', followUp: fu({ id: 'a', at: 2_000 }) },
    { id: 'j2', botId: 'b1', followUp: fu({ id: 'b', at: 1_000 }) },
    { id: 'j3', botId: 'b2', followUp: fu({ id: 'c', at: 500 }) },
    { id: 'plain', botId: 'b1', followUp: null },
  ]
  const ended = [fu({ id: 'd', state: 'expired', endedAt: 10, botId: 'b1' }), fu({ id: 'e', state: 'cancelled', endedAt: 20, botId: 'b1' }), fu({ id: 'g', state: 'fired', endedAt: 30, botId: 'b2' })]
  const all = groupFollowUps(jobs, ended)
  assert.deepEqual(all.coming.map((f) => f.id), ['c', 'b', 'a'])
  assert.deepEqual(all.earlier.map((f) => f.id), ['g', 'e', 'd'])
  const mine = groupFollowUps(jobs, ended, 'b1')
  assert.deepEqual(mine.coming.map((f) => f.id), ['b', 'a'])
  assert.deepEqual(mine.earlier.map((f) => f.id), ['e', 'd'])
  assert.deepEqual(withoutFollowUps(jobs).map((j) => j.id), ['plain'])
  const none = groupFollowUps([{ botId: 'b1', followUp: null }], [])
  assert.equal(none.coming.length + none.earlier.length, 0)
})

test('the tile says the day over the time', () => {
  const now = at(9, 0)
  assert.deepEqual(tileLabel(at(15, 0), now), { day: 'TODAY', time: '15:00' })
  assert.deepEqual(tileLabel(at(3, 45, 9), now), { day: 'WED', time: '3:45' })
  assert.deepEqual(tileLabel(at(8, 0, 20), now), { day: '20 DEC', time: '8:00' })
  assert.equal(clock(at(9, 2)), '9:02')
})

test('each state says its line', () => {
  assert.equal(stateLine(fu({ quote: 'I’ll look again at 3 pm.' })), '“I’ll look again at 3 pm.”')
  assert.equal(stateLine(fu({ quote: 'Remind me the night before', ownerRequested: true })), 'You: “Remind me the night before”')
  assert.equal(stateLine(fu({ notify: { kind: 'held', until: at(23, 30) } })), 'Quiet hours · set for 23:30')
  assert.equal(stateLine(fu({ state: 'fired', endedAt: at(9, 2), endedWhy: 'all green' })), 'Posted 9:02 · all green')
  assert.equal(stateLine(fu({ state: 'fired', endedAt: at(9, 2), notify: { kind: 'silent', countToday: 4 } })), 'Posted without sound · 4 today already')
  assert.equal(stateLine(fu({ state: 'expired', endedWhy: 'Sarah replied 10:41' })), 'Not needed · Sarah replied 10:41')
  assert.equal(stateLine(fu({ state: 'cancelled', endedAt: at(10, 12), endedWhy: 'cancelled by Kai', agent: 'personal' })), 'Cancelled by you 10:12')
  assert.equal(stateLine(fu({ state: 'cancelled', endedWhy: 'cancelled by personal: trip moved', agent: 'personal' })), 'Cancelled by personal · trip moved')
})

function fakeTimers() {
  const pending = new Map<number, () => void>()
  let n = 0
  const sched: Scheduler = { set: (fn) => (pending.set(++n, fn), n), clear: (h) => void pending.delete(h as number) }
  return { sched, pending, run: () => {
    const due = [...pending.values()]
    pending.clear()
    due.forEach((f) => f())
  } }
}

test('cancel waits for its Undo: nothing is sent while it waits, undo sends nothing, a double cancel sends one', () => {
  const t = fakeTimers()
  const sent: string[] = []
  const p = new PendingCancels((f) => void sent.push(f.jobId), () => {}, t.sched)
  const row = fu({ id: 'a' })
  p.start(row)
  p.start(row)
  assert.equal(t.pending.size, 1)
  assert.equal(p.has('a'), true)
  p.undo('a')
  assert.equal(p.has('a'), false)
  t.run()
  assert.deepEqual(sent, [])
  // Undo, then cancel again works.
  p.start(row)
  t.run()
  assert.deepEqual(sent, ['fu-f'])
  // Once sent, another tap sends no second remove.
  p.start(row)
  t.run()
  assert.deepEqual(sent, ['fu-f'])
  // A refused remove lets the row be cancelled again.
  p.failed('a')
  p.start(row)
  t.run()
  assert.equal(sent.length, 2)
})

test('leaving the page commits a cancel that is waiting', () => {
  const t = fakeTimers()
  const sent: string[] = []
  const p = new PendingCancels((f) => void sent.push(f.id), () => {}, t.sched)
  const a = fu({ id: 'a' })
  const b = fu({ id: 'b' })
  p.start(a)
  p.flush([a, b])
  assert.deepEqual(sent, ['a'])
  assert.equal(t.pending.size, 0)
})
