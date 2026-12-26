import assert from 'node:assert/strict'
import { test } from 'node:test'
import { canRetryHeld, heldSend } from './held-send.ts'

const send = { state: 'aLaterState', text: 'Host words', group: 'g' }
const failed = (data: object) => ({ kind: 'user', createdAt: 0, data: { status: 'failed', ...data } })

test('held is a failed user message with send, whatever its state says', () => {
  assert.equal(heldSend(failed({ send }))?.text, 'Host words')
  assert.equal(heldSend(failed({})), null)
  assert.equal(heldSend({ kind: 'user', data: { status: 'queued', send } }), null)
  assert.equal(heldSend({ kind: 'tool', data: { status: 'failed', send } }), null)
})

test('the owner may retry any held message; an invited person only their own', () => {
  const own = failed({ send, clientNonce: 'n' })
  const theirs = failed({ send, sender: { person: 'ann' } })
  assert.equal(canRetryHeld(own, false), true)
  assert.equal(canRetryHeld(theirs, false), false)
  assert.equal(canRetryHeld(failed({ send }), false), false)
  assert.equal(canRetryHeld(theirs, true), true)
  assert.equal(canRetryHeld(failed({ send }), true), true)
})
