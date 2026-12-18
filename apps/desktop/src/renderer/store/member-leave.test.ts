import assert from 'node:assert/strict'
import { test } from 'node:test'
import { canLeave, leaveAll, leaveWords, type LeaveDeps, type LeaveTarget } from './member-leave.ts'

const target = (computerId: string, over: Partial<LeaveTarget> = {}): LeaveTarget => ({ computerId, name: computerId, membershipId: `m-${computerId}`, reported: true, ...over })

function deps(failing: string[] = [], offline = false) {
  const calls: string[] = []
  const d: LeaveDeps = {
    leave: async (id, m) => {
      calls.push(`${id}:${m}`)
      if (failing.includes(id)) throw new Error('x')
    },
    forget: (id) => void calls.push(`forget ${id}`),
    refresh: () => void calls.push('refresh'),
    isOffline: () => offline,
  }
  return { d, calls }
}

test('the words are the iPhone words', () => {
  assert.equal(leaveWords.title('Kai'), "Leave Kai's agents?")
  assert.equal(leaveWords.row('Wes'), "Leave Wes' agents")
  assert.equal(leaveWords.message('Kai', []), "Kai's agents and rooms stop working for you on all your devices. Kai sees that you left, and has to share again for you to come back.")
  assert.match(leaveWords.message('Kai', ['Google Drive']), /devices, and your Google Drive sign-in is deleted\. Kai sees/)
})

test('leave shows when one computer reported it, never otherwise', () => {
  assert.equal(canLeave([target('a', { reported: false }), target('b')]), true)
  assert.equal(canLeave([target('a', { reported: false })]), false)
})

test('every computer is left once, then forgotten', async () => {
  const { d, calls } = deps()
  assert.deepEqual(await leaveAll([target('a'), target('b')], 'Kai', d), { kind: 'left' })
  assert.deepEqual(calls, ['a:m-a', 'forget a', 'b:m-b', 'forget b', 'refresh'])
})

test('a partial result says what was left and what did not answer', async () => {
  const { d } = deps(['b'])
  const out = await leaveAll([target('a', { name: 'Studio Mac' }), target('b', { name: 'MacBook' })], 'Kai', d)
  assert.deepEqual(out, { kind: 'failed', failure: { title: 'Left on Studio Mac', detail: "MacBook didn't answer.", canRetry: true } })
})

test('a computer too old to leave is skipped, not called', async () => {
  const { d, calls } = deps()
  const out = await leaveAll([target('a', { reported: false, name: 'Old Mac' }), target('b', { membershipId: null, name: 'Odd Mac' })], 'Kai', d)
  assert.deepEqual(calls, [])
  assert.deepEqual(out, { kind: 'failed', failure: leaveWords.refused('Kai') })
  const some = await leaveAll([target('a'), target('b', { reported: false, name: 'Old Mac' })], 'Kai', deps().d)
  assert.deepEqual(some, { kind: 'failed', failure: { title: 'Left on a', detail: 'Old Mac needs a Kith update before you can leave it.', canRetry: false } })
})

test('no connection is told apart from a refusal', async () => {
  const out = await leaveAll([target('a')], 'Kai', deps(['a'], true).d)
  assert.deepEqual(out, { kind: 'failed', failure: leaveWords.noConnection('Kai') })
})
