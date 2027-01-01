import assert from 'node:assert/strict'
import { test } from 'node:test'
import { deleteOutcome, deleteWords, neverSent, outcomeWords, tryDelete, type DeleteAnswer, type DeletePreview } from './delete-account.ts'

const none: DeletePreview = { macs: [], sharers: [], people: [], bots: [] }
const person = (name: string | null) => ({ userId: `user_${name}`, name })
const nobody = { people: [], all: true }
const known = { macs: [], shared: false }
const refused = (code: string, unsent = false) => ({ ok: false as const, error: { status: 500, code, message: null, unsent } })

test('the question names what goes, who loses access and what stays', () => {
  assert.deepEqual(deleteWords(none, known, nobody), {
    goes: ['Your name, email and photo, and your chats with people.'],
    loses: null,
    stays: ['Messages you sent, for the people who got them.'],
  })
  const w = deleteWords(
    { macs: ['Studio Mac'], sharers: [person('Rowan Pike')], people: [person('Ines Duarte'), person('Callum Bright')], bots: [] },
    known,
    { people: [{ name: 'Callum Bright', chats: ['telegram'] }, { name: 'Ines Duarte', chats: [] }], all: true },
  )
  assert.deepEqual(w.goes.slice(1), ['Your access to Rowan Pike’s agents and groups.', 'Reaching Studio Mac from your phone and the web.'])
  assert.equal(w.loses?.text, 'Ines Duarte and Callum Bright lose access to your agents and groups in Kith.')
  assert.deepEqual(w.stays.slice(0, 2), ['Your agents, their chats and your files, on Studio Mac.', 'Callum Bright can still use your agents in Telegram.'])
})

test('counts: two sharers, three Macs, one person, four with a bot', () => {
  const w = (p: Partial<DeletePreview>) => deleteWords({ ...none, ...p }, known, nobody)
  assert.equal(w({ sharers: [person('Rowan Pike'), person('Ada Whitlock')] }).goes[1], 'Your access to Rowan Pike’s and Ada Whitlock’s agents and groups.')
  assert.equal(w({ sharers: [person('A'), person('B'), person('C')] }).goes[1], 'Your access to agents and groups shared with you.')
  assert.equal(w({ macs: ['A', 'B'] }).goes[1], 'Reaching A and B from your phone and the web.')
  assert.equal(w({ macs: ['A', 'B', 'C'] }).goes[1], 'Reaching your 3 Macs from your phone and the web.')
  assert.equal(w({ people: [person('Ines')] }).loses?.text, 'Ines loses access to your agents and groups in Kith.')
  const four = w({ people: [person('Ines'), person('Callum'), person('Ada')], bots: ['Rex'] }).loses
  assert.equal(four?.text, 'Ines, Callum and 2 more lose access to your agents and groups in Kith.')
  assert.equal(four?.faces.length, 3)
})

test('names that are not known are left out, never the line', () => {
  const everyone = 'Everyone you invited loses access to your agents and groups in Kith.'
  assert.deepEqual(deleteWords({ ...none, people: [person('Ines'), person(null)] }, known, nobody).loses, { text: everyone, faces: [] })
  const offline = deleteWords(null, { macs: ['Studio Mac'], shared: true }, { people: [], all: false })
  assert.equal(offline.loses?.text, everyone)
  assert.equal(offline.goes[1], 'Your access to agents and groups shared with you.')
  assert.equal(offline.stays[1], 'Anyone who linked Telegram, Discord or Slack can still use your agents there.')
})

test('a lost answer is never a failure, also on the tries after it', () => {
  assert.deepEqual(deleteOutcome({ ok: true, appleLeft: null }, false), { kind: 'deleted', appleLeft: false })
  assert.deepEqual(deleteOutcome(refused('accountDeleted'), true), { kind: 'deleted', appleLeft: false })
  assert.deepEqual(deleteOutcome(refused('unreachable', true), false), { kind: 'failed', offline: true })
  assert.deepEqual(deleteOutcome(refused('signedOut', true), false), { kind: 'failed', offline: false })
  assert.deepEqual(deleteOutcome(refused('internal'), false), { kind: 'failed', offline: false })
  for (const code of ['unreachable', 'deleteUnsure', 'http502', 'aWordFromLater']) assert.deepEqual(deleteOutcome(refused(code), false), { kind: 'unsure' }, code)
  for (const r of [refused('unreachable', true), refused('internal'), refused('signedOut', true)]) assert.deepEqual(deleteOutcome(r, true), { kind: 'unsure' })
})

test('a lost answer is remembered for its account until the delete is settled', async () => {
  let ids: string[] = []
  const unsettled = { get: () => ids, set: (next: string[]) => void (ids = next) }
  let held = true
  // Each call is a new question: nothing is carried over but `unsettled`.
  const attempt = (userId: string, answer: DeleteAnswer) => tryDelete(userId, unsettled, async () => answer, async () => held)
  const offline = refused('unreachable', true)

  assert.deepEqual(await attempt('user_1', offline), { kind: 'failed', offline: true })
  assert.deepEqual(await attempt('user_1', refused('unreachable')), { kind: 'unsure' })
  assert.deepEqual(await attempt('user_1', offline), { kind: 'unsure' })
  assert.deepEqual(await attempt('user_2', offline), { kind: 'failed', offline: true })
  held = false
  assert.deepEqual(await attempt('user_1', offline), { kind: 'deleted', appleLeft: false })
  assert.deepEqual(ids, [])

  // The app can quit before the answer comes, so the note is there while the request is on its way.
  await tryDelete('user_1', unsettled, async () => (assert.deepEqual(ids, ['user_1']), { ok: true, appleLeft: null }), async () => held)
  assert.deepEqual(ids, [])
})

test('only an error from before a connection says nothing left', () => {
  const failed = (cause?: object) => Object.assign(new TypeError('fetch failed'), { cause })
  assert.equal(neverSent(failed({ code: 'ENOTFOUND' })), true)
  assert.equal(neverSent(failed({ errors: [{ code: 'ECONNREFUSED' }, { code: 'ENETUNREACH' }] })), true)
  assert.equal(neverSent(failed({ code: 'ECONNRESET' })), false)
  assert.equal(neverSent(failed({ errors: [{ code: 'ECONNREFUSED' }, { code: 'ECONNRESET' }] })), false)
  assert.equal(neverSent(new DOMException('timed out', 'TimeoutError')), false)
})

test('the result line', () => {
  const done = { kind: 'deleted' as const, appleLeft: false }
  assert.equal(outcomeWords(done, [], null), 'Your account is deleted. You’re signed out on all your devices.')
  assert.equal(outcomeWords(done, ['Studio Mac'], null), 'Your account is deleted. Your agents and chats are still on Studio Mac.')
  assert.equal(outcomeWords(done, ['Studio Mac'], 'ines@example.com'), 'Your account is deleted. Your agents and chats are still on Studio Mac. You’re now using ines@example.com.')
  assert.equal(
    outcomeWords({ kind: 'deleted', appleLeft: true }, [], null),
    'Your account is deleted. You’re signed out on all your devices. To finish, open Settings on your iPhone, your name, Sign in with Apple, and remove Kith.',
  )
  assert.match(outcomeWords({ kind: 'failed', offline: true }, [], null), /^Couldn’t delete your account\. No connection\. Nothing was deleted/)
})
