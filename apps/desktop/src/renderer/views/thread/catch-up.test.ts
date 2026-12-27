import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry } from '../../../shared/models.ts'
import { canStart, failure, newestSeq, offerFor, offerText, OVER_LIMIT, readPoint, readPointKey, resolved, saveReadPoint, writingText } from './catch-up.ts'

const line = (seq: number, over: Partial<Entry> = {}): Entry =>
  ({ id: `e${seq}`, seq, botId: 'room', threadId: null, rev: 1, kind: 'user', turn: 1, data: { text: 'hi' }, createdAt: seq * 1000, updatedAt: 0, ...over })
const lines = (from: number, n: number) => Array.from({ length: n }, (_, i) => line(from + i))
const map = () => {
  const m = new Map<string, string>()
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v) }
}

test('10 new messages offer a catch-up, 9 do not', () => {
  const old = lines(1, 5)
  assert.equal(offerFor([...old, ...lines(6, 9)], 5, false), null)
  assert.deepEqual(offerFor([...old, ...lines(6, 10)], 5, false), { count: 10, partial: false })
  assert.equal(offerText({ count: 23, partial: false }), '23 new messages')
})

test('only people and final agent lines of the main chat count', () => {
  const noise = [
    line(10, { threadId: 't1' }), line(11, { kind: 'notice', data: { text: 'x' } }), line(12, { kind: 'agent', data: { text: 'tool' } }),
    line(13, { kind: 'permission' }), line(14, { aside: true }),
  ]
  assert.equal(offerFor([...lines(1, 9), ...noise], 0, false), null)
  assert.deepEqual(offerFor([...lines(1, 9), ...noise, line(15, { kind: 'agent', data: { text: 'done', final: true } })], 0, false), { count: 10, partial: false })
})

test('no read point, no offer', () => {
  assert.equal(offerFor(lines(1, 50), null, false), null)
})

test('a history window that starts after the point only holds a floor: 100+', () => {
  const o = offerFor(lines(200, 100), 50, true)
  assert.deepEqual(o, { count: 100, partial: true })
  assert.equal(offerText(o!), '100+ new messages')
  assert.equal(writingText(o!, null), 'Catching up on 100+ messages…')
  assert.equal(writingText(o!, 140), 'Catching up on 140 messages…')
  // Older history loaded past the point: the count is whole.
  assert.deepEqual(offerFor([line(40), ...lines(200, 12)], 50, true), { count: 12, partial: false })
  assert.equal(offerText({ count: 37, partial: true }), '37+ new messages')
})

test('the read point is kept per room and per stay, and only moves forward', () => {
  const s = map()
  assert.equal(readPoint(s, 'room', 3), null)
  saveReadPoint(s, 'room', 3, 40)
  saveReadPoint(s, 'room', 3, 30)
  assert.equal(readPoint(s, 'room', 3), 40)
  assert.equal(readPoint(s, 'room', 4), null, 'a new stay has no point, so no offer')
  assert.equal(readPoint(s, 'other', 3), null)
  saveReadPoint(s, 'room', null, 7)
  assert.equal(readPoint(s, 'room', null), 7, 'the owner has one stay')
})

test('a message still sending does not become the read point, and a stored one reads as none', () => {
  const sending = line(Number.MAX_SAFE_INTEGER, { id: 'local-n1' })
  assert.equal(newestSeq([...lines(1, 5), sending]), 5)
  assert.equal(newestSeq([sending]), 0)
  const s = map()
  // What a build before this one stored: no point, and the next save heals it.
  s.setItem(readPointKey('room', 3), String(Number.MAX_SAFE_INTEGER))
  assert.equal(readPoint(s, 'room', 3), null)
  saveReadPoint(s, 'room', 3, 40)
  assert.equal(readPoint(s, 'room', 3), 40)
})

test('a finished call: summary, an empty one drops the offer, usage refusal stays plain', () => {
  assert.deepEqual(resolved({ text: ' Ben waits. ', used: 23, total: 30 }), { kind: 'written', text: 'Ben waits.', count: 23 })
  assert.equal(resolved({ text: '  ', used: 0, total: 0 }), null)
  assert.deepEqual(failure(new Error(OVER_LIMIT)), { kind: 'failed', why: OVER_LIMIT })
  assert.deepEqual(failure(new Error('no agent in this room')), { kind: 'failed', why: null })
})

test('a second tap while writing does not start another', () => {
  assert.equal(canStart({ kind: 'offer' }), true)
  assert.equal(canStart({ kind: 'writing' }), false)
  assert.equal(canStart({ kind: 'failed', why: null }), true)
})

test('messages that arrive after the room opened never make or grow the offer', () => {
  const old = lines(1, 5)
  // Opened with 3 new, then 10 arrive live: no offer.
  assert.equal(offerFor([...old, ...lines(6, 13)], 5, false, 8), null)
  // Opened with 12 new, 5 more arrive live: the offer stays at 12.
  assert.deepEqual(offerFor([...old, ...lines(6, 17)], 5, false, 17), { count: 12, partial: false })
  // History still loading at open: no offer yet.
  assert.equal(offerFor([...old, ...lines(6, 12)], 5, false, null), null)
})
