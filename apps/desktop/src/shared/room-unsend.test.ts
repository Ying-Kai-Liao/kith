import assert from 'node:assert/strict'
import { test } from 'node:test'
import { canUnsend, inUnsendWindow, isUnsent, ROOM_UNSEND_WINDOW_SECS, type UnsendFacts } from './room-unsend.ts'

const T = 1_000_000
const msg = (data: UnsendFacts['data'] = {}, kind = 'user'): UnsendFacts => ({ kind, createdAt: T, data: { status: 'sent', ...data } })
const owner = { room: true, member: false, now: T + 1000 }
const member = { room: true, member: true, now: T + 1000 }

test('the window is 600 seconds from createdAt', () => {
  assert.equal(ROOM_UNSEND_WINDOW_SECS, 600)
  assert.ok(inUnsendWindow(T, T + 599_999))
  assert.ok(!inUnsendWindow(T, T + 600_000))
})

test('the owner can unsend their own sent message in a room inside the window, not after', () => {
  assert.ok(canUnsend(msg(), owner))
  assert.ok(canUnsend(msg({ prompter: { kind: 'app' } }), owner))
  assert.ok(!canUnsend(msg(), { ...owner, now: T + 600_000 }))
})

test("the owner can't unsend a person's, a bot's, an agent's or an unsent message", () => {
  assert.ok(!canUnsend(msg({ sender: { person: 'p1' } }), owner))
  assert.ok(!canUnsend(msg({ sender: { botId: 'b1' } }), owner))
  assert.ok(!canUnsend(msg({ prompter: { kind: 'agent' } }), owner))
  assert.ok(!canUnsend(msg({ status: 'unsent' }), owner))
  assert.ok(!canUnsend(msg({}, 'agent'), owner))
})

test('a member can unsend only their own message (the one that carries their clientNonce)', () => {
  assert.ok(canUnsend(msg({ clientNonce: 'n', sender: { person: 'me' } }), member))
  assert.ok(!canUnsend(msg({ sender: { person: 'other' } }), member))
  assert.ok(!canUnsend(msg(), member))
  assert.ok(!canUnsend(msg({ clientNonce: 'n' }), { ...member, now: T + 700_000 }))
})

test('rows not yet acked, failed or cancelled keep their own controls', () => {
  for (const status of ['sending', 'failed', 'cancelled']) assert.ok(!canUnsend(msg({ status }), owner))
})

test('1:1 chats: queued only, at any age', () => {
  const one = { room: false, member: false, now: T + 99_999_999 }
  assert.ok(canUnsend(msg({ status: 'queued' }), one))
  assert.ok(!canUnsend(msg(), one))
})

test('isUnsent reads the tombstone status', () => {
  assert.ok(isUnsent({ data: { status: 'unsent' } }))
  assert.ok(!isUnsent({ data: { status: 'sent' } }))
  assert.ok(!isUnsent({ data: {} }))
})
