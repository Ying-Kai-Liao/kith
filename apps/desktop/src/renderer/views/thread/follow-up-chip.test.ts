import assert from 'node:assert/strict'
import { test } from 'node:test'
import { chipsByEntry, chipTap, chipText, followUpOfReply, replyLineText, type ChipFollowUp } from './follow-up-chip.ts'

const at = (h: number, m = 0, day = 8) => new Date(2026, 11, day, h, m).getTime()
const fu = (over: Partial<ChipFollowUp> = {}): ChipFollowUp => ({
  id: 'f1', jobId: 'fu-1', state: 'coming', reason: 'check the backup', at: at(15), quote: 'Look again at 3 pm',
  source: { chat: 'b', thread: null, entry: 'e1' }, ...over,
})
const now = at(9)

test('a coming follow-up reads today, tomorrow or the date', () => {
  assert.equal(chipText(fu(), now), 'today 15:00')
  assert.equal(chipText(fu({ at: at(7, 5, 9) }), now), 'tomorrow 07:05')
  assert.match(chipText(fu({ at: at(7, 5, 12) }), now), /^12 Dec 07:05$/)
})

test('an ended follow-up reads done with its time, not needed or cancelled', () => {
  assert.equal(chipText(fu({ state: 'fired', endedAt: at(15, 2) }), now), 'done 15:02')
  assert.equal(chipText(fu({ state: 'expired' }), now), 'not needed')
  assert.equal(chipText(fu({ state: 'cancelled' }), now), 'cancelled')
})

test('chips go under the source entry; no source, no chip; several stack in time order', () => {
  const map = chipsByEntry([fu({ id: 'b', at: at(16) }), fu({ id: 'a' }), fu({ id: 'c', source: null }), fu({ id: 'd', source: { chat: 'b', thread: null, entry: null } })])
  assert.deepEqual(map.get('e1')?.map((f) => f.id), ['a', 'b'])
  assert.equal(map.size, 1)
})

test('the reply is found by the entry mark, else by the listing', () => {
  const list = [fu({ id: 'a', state: 'fired', reply: { chat: 'b', entry: 'r1' } }), fu({ id: 'b', state: 'fired', reply: { chat: 'b', entry: 'r2' } })]
  assert.equal(followUpOfReply(list, 'r2', { id: 'a' })?.id, 'a')
  assert.equal(followUpOfReply(list, 'r2', undefined)?.id, 'b')
  assert.equal(followUpOfReply(list, 'zz', undefined), null)
})

test('the reply line quotes the owner, else the reason', () => {
  assert.equal(replyLineText(fu()), 'Look again at 3 pm')
  assert.equal(replyLineText(fu({ quote: null })), 'check the backup')
  assert.equal(replyLineText(fu(), 'from the mark'), 'from the mark')
})

test('tap: menu while coming, reply once done, nothing for the rest', () => {
  assert.equal(chipTap(fu()), 'menu')
  assert.equal(chipTap(fu({ state: 'fired', reply: { chat: 'b', entry: 'r' } })), 'reply')
  assert.equal(chipTap(fu({ state: 'fired' })), null)
  assert.equal(chipTap(fu({ state: 'cancelled' })), null)
})
