import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry } from '../../../shared/models.ts'
import { liveVersion, mergeRoom } from './topic-rooms.ts'

const entry = (id: string, rev: number, final: boolean): Entry =>
  ({ id, seq: 1, botId: 'egan', threadId: 'r1', rev, kind: 'agent', turn: 1, data: { text: 'x', final }, createdAt: 1000, updatedAt: 0 })

test('a live reply turned final in place moves the live version, and the merge takes the final copy', () => {
  const fetched = [entry('a', 5, false)]
  const before = [entry('a', 5, false), entry('b', 9, true)]
  // The host updates the same entry: same id, same count, a higher rev.
  const after = [entry('a', 10, true), entry('b', 9, true)]
  assert.notEqual(liveVersion(after), liveVersion(before))
  assert.equal(mergeRoom(fetched, after).find((e) => e.id === 'a')!.data.final, true)
  // An older fetch never replaces the newer live copy.
  assert.equal(mergeRoom(after, fetched).find((e) => e.id === 'a')!.data.final, true)
})

test('the live version also moves when an entry arrives, and holds when nothing changed', () => {
  const one = [entry('a', 5, true)]
  assert.equal(liveVersion([...one]), liveVersion(one))
  // A line still being sent has no rev of its own yet: the count moves.
  assert.notEqual(liveVersion([...one, entry('local', 0, false)]), liveVersion(one))
  assert.notEqual(liveVersion([]), liveVersion(one))
})
