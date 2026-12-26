import { test } from 'node:test'
import assert from 'node:assert/strict'
import { routineOf } from './room-routine.ts'

const agent = (routine: unknown) => ({ kind: 'agent', data: { routine } })

test("a routine's answer names the routine", () => {
  assert.deepEqual(routineOf(agent({ id: 'reading-list', name: 'Reading list', run: 'r1' })), { id: 'reading-list', name: 'Reading list', run: 'r1' })
})

test('an ordinary message and an older host name none', () => {
  assert.equal(routineOf({ kind: 'agent', data: {} }), null)
  assert.equal(routineOf(agent(null)), null)
})

test('only an agent message carries it', () => {
  assert.equal(routineOf({ kind: 'user', data: { routine: { id: 'a', name: 'A', run: 'r' } } }), null)
})

test('a stamp without an id or a name is not drawn; a missing run is kept as empty', () => {
  assert.equal(routineOf(agent({ name: 'Reading list', run: 'r1' })), null)
  assert.equal(routineOf(agent({ id: 'a', name: '  ', run: 'r1' })), null)
  assert.equal(routineOf(agent('reading-list')), null)
  assert.deepEqual(routineOf(agent({ id: 'a', name: ' Agenda ' })), { id: 'a', name: 'Agenda', run: '' })
})
