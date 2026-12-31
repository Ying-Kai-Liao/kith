import assert from 'node:assert/strict'
import { test } from 'node:test'
import { groupCount } from './group-count.ts'

test('people and agents, zero left out, singular right', () => {
  assert.equal(groupCount(3, 1), '3 people, 1 agent')
  assert.equal(groupCount(3, 0), '3 people')
  assert.equal(groupCount(1, 2), '2 agents')
  assert.equal(groupCount(0, 1), '1 agent')
  assert.equal(groupCount(2, 3), '2 people, 3 agents')
  assert.equal(groupCount(1, 0), 'Only you')
  assert.equal(groupCount(0, 0), 'Only you')
})
