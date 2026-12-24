import assert from 'node:assert/strict'
import test from 'node:test'
import { lastMessageLine, rowLine } from './row-line.ts'

test('the row shows the summary only when the setting is on and one is visible', () => {
  const base = { lastMessage: 'last words', lastSummary: 'A summary.', rowShowsSummary: true }
  assert.equal(rowLine(base), 'A summary.')
  assert.equal(rowLine({ ...base, rowShowsSummary: false }), 'last words', 'setting off')
  assert.equal(rowLine({ ...base, lastSummary: null }), 'last words', 'no summary yet, or hidden from this viewer')
  assert.equal(rowLine({ ...base, lastSummary: '  ' }), 'last words')
  assert.equal(rowLine({ rowShowsSummary: true, lastSummary: null, lastMessage: null }), null)
})

test("an unsent last message reads Message unsent, not an empty You:", () => {
  assert.equal(lastMessageLine("You: "), "Message unsent")
  assert.equal(lastMessageLine("You:"), "Message unsent")
  assert.equal(lastMessageLine("You: hi"), "You: hi")
  assert.equal(lastMessageLine(null), null)
  assert.equal(rowLine({ rowShowsSummary: false, lastSummary: null, lastMessage: "You: " }), "Message unsent")
})
