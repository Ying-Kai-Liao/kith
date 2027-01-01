import assert from 'node:assert/strict'
import { test } from 'node:test'
import { joinsByItself } from './join-rule.ts'

test('a computer joins by itself when it never had an owner or goes back to its last one', () => {
  assert.equal(joinsByItself({ enabled: true }, 'user_kai'), true)
  assert.equal(joinsByItself({ enabled: true, owner: null, lastOwner: 'user_kai' }, 'user_kai'), true)
})

test('after the first account is deleted, a second one signed in here does not take the computer', () => {
  const held = { enabled: true, owner: { userId: 'user_kai' }, ownerChange: { owner: null }, lastOwner: 'user_kai' }
  assert.equal(joinsByItself(held, 'user_second'), false)
  // Leaving was accepted, or the host just started and has not pulled yet.
  assert.equal(joinsByItself({ enabled: true, owner: null, lastOwner: 'user_kai' }, 'user_second'), false)
})

test('never with the cloud off or an owner already there', () => {
  assert.equal(joinsByItself({ enabled: false }, 'user_kai'), false)
  assert.equal(joinsByItself({ enabled: true, owner: { userId: 'user_kai' } }, 'user_kai'), false)
  assert.equal(joinsByItself(null, 'user_kai'), false)
})
