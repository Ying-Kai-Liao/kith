import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Contact } from '../../shared/cloud-contract.gen.ts'
import type { ShareCard } from '../../shared/people-share.ts'
import type { StoredMessage } from './person-chat-history.ts'
import { threadEntries, personRow } from './person-chat-view.ts'
import { ShareOpener, type OpenDeps } from './share-open.ts'

const card = (over: Partial<ShareCard> = {}): ShareCard => ({
  card: 'sc_1', msgId: 'm1', at: 1, owner: 'user_kai', computerId: 'mac-1',
  agents: [{ agent: 'designer', name: 'Designer', level: 'ask', line: null, stopped: false }],
  inviteId: 'inv_1', token: 'tok', expiresAt: 10_000, openedAt: null, ...over,
})

function rig(over: Partial<OpenDeps> = {}) {
  const log: string[] = []
  const deps: OpenDeps = {
    isMember: () => false,
    startChat: async (c, a) => (log.push(`chat ${c} ${a}`), true),
    join: async (l) => (log.push(`join ${l.computerId} ${l.inviteId} ${l.token}`), { ok: true }),
    send: async (e, c) => (log.push(`send ${e} ${c}`), true),
    now: () => 5_000,
    ...over,
  }
  return { opener: new ShareOpener(deps), log }
}

test('Open on a card of a computer this device is not on joins with the card\'s invite, starts the chat, then tells the owner once', async () => {
  let member = false
  const { opener, log } = rig({ isMember: () => member, join: async () => ((member = true), { ok: true }) })
  await opener.open(card(), 'Kai')
  await opener.open(card(), 'Kai')
  // The second press is a member now: it opens the chat again and says nothing more to the owner.
  assert.deepEqual(log, ['chat mac-1 designer', 'send shareOpened sc_1', 'chat mac-1 designer'])
})

test('Open as a member starts the chat without joining', async () => {
  const { opener, log } = rig({ isMember: () => true })
  await opener.open(card({ token: null, inviteId: null }), 'Kai')
  assert.deepEqual(log, ['chat mac-1 designer', 'send shareOpened sc_1'])
})

test('with no token, or an expired invite, Open asks the owner\'s Mac to send it again and joins nothing', async () => {
  for (const c of [card({ token: null }), card({ expiresAt: 4_000 })]) {
    const { opener, log } = rig()
    await opener.open(c, 'Kai')
    assert.deepEqual(log, ['send shareReopen sc_1'])
    assert.equal(opener.state('sc_1').kind, 'asking')
  }
})

test('a join that fails says the join\'s words and sends no shareOpened', async () => {
  const { opener, log } = rig({ join: async () => ({ ok: false, text: 'You removed Kai. Nothing to join.' }) })
  await opener.open(card(), 'Kai')
  assert.deepEqual(opener.state('sc_1'), { kind: 'failed', text: 'You removed Kai. Nothing to join.' })
  assert.deepEqual(log, [])
})

test('a stopped card has no Open; a card already marked opened is not told again', async () => {
  const stopped = rig()
  await stopped.opener.open(card({ agents: [{ agent: 'designer', name: 'Designer', level: 'ask', line: null, stopped: true }] }), 'Kai')
  assert.deepEqual(stopped.log, [])
  const known = rig({ isMember: () => true })
  await known.opener.open(card({ openedAt: 3 }), 'Kai')
  assert.deepEqual(known.log, ['chat mac-1 designer'])
})

// ---- the thread: what a card in a chat is believed from ----

const contact = { contactId: 'ct_1', other: { userId: 'user_kai', name: 'Kai' }, role: 'invitee', epoch: 1, base: 1, live: true } as Contact
const msg = (msgId: string, ts: number, share: StoredMessage['share'], sealer: StoredMessage['sealer'], mine = false): StoredMessage =>
  ({ msgId, contactId: 'ct_1', epoch: 1, mine, text: `fallback ${msgId}`, ts, state: 'ok', share, sealer })
const shared = { event: 'agentShared' as const, ofUser: 'user_kai', card: 'sc_1', computerId: 'mac-1', agents: [{ agent: 'designer', name: 'Designer', level: 'ask' as const }] }

test('the thread draws a card where the Mac sealed it, and shows the fallback text where a phone did', () => {
  const real = threadEntries([msg('a', 10, shared, { userId: 'user_kai', computerId: 'mac-1' })], contact, 100, 'user_me')
  assert.deepEqual(real.filter((e) => e.kind === 'card').map((e) => e.kind === 'card' && e.mine), [false])
  const forged = threadEntries([msg('b', 10, shared, { userId: 'user_kai', computerId: null })], contact, 100, 'user_me')
  assert.equal(forged.some((e) => e.kind === 'card'), false)
  assert.equal(forged.some((e) => e.kind === 'message' && e.message.text === 'fallback b'), true)
})

test('contactAdded reads "<name> added you · From your code or link", and only when the sender says it of themselves', () => {
  const ev = (via: string, ofUser = 'user_kai') => ({ event: 'contactAdded' as const, ofUser, via })
  const code = threadEntries([msg('a', 10, ev('scan'), { userId: 'user_kai', computerId: null })], contact, 100, 'user_me')
  assert.ok(code.some((e) => e.kind === 'system' && e.text === 'Kai added you · From your code'))
  const link = threadEntries([msg('a', 10, ev('link'), { userId: 'user_kai', computerId: null })], contact, 100, 'user_me')
  assert.ok(link.some((e) => e.kind === 'system' && e.text === 'Kai added you · From your link'))
  const lie = threadEntries([msg('a', 10, ev('scan', 'user_other'), { userId: 'user_kai', computerId: null })], contact, 100, 'user_me')
  assert.equal(lie.some((e) => e.kind === 'system' && e.text.includes('added you')), false)
  assert.ok(lie.some((e) => e.kind === 'message'))
})

test('a chat that did not open tells the owner nothing', async () => {
  const { opener, log } = rig({ isMember: () => true, startChat: async () => false })
  await opener.open(card(), 'Kai')
  assert.equal(opener.state('sc_1').kind, 'failed')
  assert.deepEqual(log, [])
})

test('the home row and the thread use this app\'s own line for an add, not a stored text that names nobody', () => {
  const add = (text: string, mine = false): StoredMessage => ({ ...msg('a', 10, { event: 'contactAdded', ofUser: 'user_kai', via: 'link' }, { userId: 'user_kai', computerId: null }), text, mine })
  const nobody: Contact = { ...contact, other: { ...contact.other, name: null } }
  for (const old of ['A guest added you', 'Someone added you', 'You were added as a contact']) {
    assert.equal(personRow(nobody, [add(old)], 0).line, 'You were added as a contact · From your link', old)
    // The name arrived since: the old line carries it.
    assert.equal(personRow(contact, [add(old)], 0).line, 'Kai added you · From your link', old)
    assert.equal(personRow(contact, [add(old, true)], 0).line, 'You added Kai · now', old)
    assert.equal(personRow(nobody, [add(old, true)], 0).line, 'You added this person · now', old)
    assert.ok(threadEntries([add(old)], nobody, 100, 'user_me').some((e) => e.kind === 'system' && e.text === 'You were added as a contact · From your link'), old)
  }
  // With a name in the text and on the contact the row reads as it did.
  assert.equal(personRow(contact, [add('Kai added you')], 0).line, 'Kai added you')
})
