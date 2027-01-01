import assert from 'node:assert/strict'
import { test } from 'node:test'
import { rowAlert, type RowAlertFacts } from './row-alert.ts'

const of = (change: Partial<RowAlertFacts>) => rowAlert({ group: true, unread: 0, unreadPeople: 0, waiting: 0, muted: false, ...change })

test("people's messages and questions are one number, with no dot beside it", () => {
  assert.deepEqual(of({ unread: 3, unreadPeople: 2, waiting: 1 }), { count: 3, dot: false, bold: true, muted: false, label: '2 new messages, 1 question waiting' })
})

test('only an agent answered: the dot', () => {
  assert.deepEqual(of({ unread: 1 }), { count: 0, dot: true, bold: true, muted: false, label: 'Unread' })
})

test('nothing unread (your own message, a join line): no marks, not bold', () => {
  assert.deepEqual(of({}), { count: 0, dot: false, bold: false, muted: false, label: null })
})

test('muted: the number stays, the name is not bold, and it says so', () => {
  assert.deepEqual(of({ unread: 5, unreadPeople: 5, muted: true }), { count: 5, dot: false, bold: false, muted: true, label: 'notifications off, 5 new messages' })
  assert.equal(of({ muted: true }).label, 'notifications off')
  assert.equal(of({ unread: 1, unreadPeople: 1, muted: true }).label, 'notifications off, 1 new message')
})

test("an older host and a chat that is no group show what they always did", () => {
  for (const change of [{ unreadPeople: undefined, unread: 4, muted: true }, { group: false, unread: 4, unreadPeople: 2 }]) {
    assert.deepEqual(of(change), { count: 0, dot: true, bold: false, muted: false, label: 'Unread' })
  }
  assert.equal(of({ group: false, waiting: 2, unread: 1 }).count, 2)
})
