import assert from 'node:assert/strict'
import { test } from 'node:test'
import { coalesced } from './rooms-again.ts'

test('a burst of entries reads the rooms once, and a later one reads again', (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  let reads = 0
  const again = coalesced(() => reads++, 500)
  for (let i = 0; i < 5; i++) { again.soon(); t.mock.timers.tick(90) }
  t.mock.timers.tick(50)
  assert.equal(reads, 1)
  again.soon()
  t.mock.timers.tick(500)
  assert.equal(reads, 2)
  again.soon()
  again.cancel()
  t.mock.timers.tick(500)
  assert.equal(reads, 2)
})
