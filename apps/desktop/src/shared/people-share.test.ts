import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { ShareSystemEvent } from './host-contract.gen.ts'
import { believed, cardStopped, cardUsable, foldShares, ownerCardLine, readContactLink, readShareEvent, receiverCardLine, removedRefusal, signedInLine, type Sealer, type ShareLine, addedBackLine, addedYouLine, contactAddedText, youAddedLine } from './people-share.ts'

const CODE = 'AbCdEfGhIjKlMnOpQrStUv'
const KAI = 'user_kai'
const BEN = 'user_ben'

test('a /p/ page link and a kith://contact link give the code, and nothing else in the URL is read', () => {
  assert.deepEqual(readContactLink(`https://kithbot.app/p/${CODE}`), { kind: 'code', code: CODE })
  assert.deepEqual(readContactLink(`  https://kithbot.app/p/${CODE}/?utm=x#k=abc \n`), { kind: 'code', code: CODE })
  assert.deepEqual(readContactLink(`kith://contact?code=${CODE}`), { kind: 'code', code: CODE })
})

test('anything that is not our link is "not a link"; our link with an odd code is a bad code', () => {
  for (const text of ['', 'hello', CODE, `https://evil.example/p/${CODE}`, `http://kithbot.app/p/${CODE}`, `https://kithbot.app/i/c/i#t=abcdefgh`, `kith://invite?c=a&i=b&t=cccccccc`, `ftp://kithbot.app/p/${CODE}`]) {
    assert.deepEqual(readContactLink(text), { kind: 'notLink' }, text)
  }
  for (const text of ['https://kithbot.app/p/short', `https://kithbot.app/p/${CODE}x`, 'https://kithbot.app/p/', 'kith://contact?code=', `kith://contact?code=${CODE.slice(1)}!`]) {
    assert.deepEqual(readContactLink(text), { kind: 'badCode' }, text)
  }
})

const shared = (over: Partial<ShareSystemEvent> = {}): ShareSystemEvent => ({
  event: 'agentShared', ofUser: KAI, card: 'sc_1', computerId: 'mac-1', inviteId: 'inv_1', token: 'tok', expiresAt: 9_999,
  agents: [{ agent: 'designer', name: 'Designer', level: 'ask', line: 'Layouts' }], ...over,
})
const fromMac = (userId = KAI, computerId = 'mac-1'): Sealer => ({ userId, computerId })
const fromPhone = (userId: string): Sealer => ({ userId, computerId: null })

test('contactAdded is believed only when ofUser is the sealing account', () => {
  const ev: ShareSystemEvent = { event: 'contactAdded', ofUser: BEN, via: 'link' }
  assert.equal(believed(ev, fromPhone(BEN), null), true)
  assert.equal(believed(ev, fromPhone(KAI), null), false)
})

test('agentShared is believed only from the account\'s computer whose id the event names', () => {
  assert.equal(believed(shared(), fromMac(), null), true)
  assert.equal(believed(shared(), fromMac(KAI, 'mac-2'), null), false, 'another computer of the account')
  assert.equal(believed(shared(), fromPhone(KAI), null), false, 'a phone never makes the token')
  assert.equal(believed(shared(), fromMac(BEN, 'mac-1'), null), false, 'ofUser is not the sealer')
  assert.equal(believed(shared({ computerId: null }), fromMac(), null), false)
})

test('shareChanged and shareStopped are believed from the computer of the card they name', () => {
  const card = { owner: KAI, computerId: 'mac-1' }
  const changed: ShareSystemEvent = { event: 'shareChanged', ofUser: KAI, card: 'sc_1', agents: [] }
  assert.equal(believed(changed, fromMac(), card), true)
  assert.equal(believed(changed, fromMac(KAI, 'mac-2'), card), false)
  assert.equal(believed(changed, fromMac(), null), false, 'no such card')
  assert.equal(believed({ ...changed, event: 'shareStopped' }, fromPhone(KAI), card), false)
})

test('shareOpened is believed only from the other account, from an app and not a computer', () => {
  const card = { owner: KAI, computerId: 'mac-1' }
  const opened: ShareSystemEvent = { event: 'shareOpened', ofUser: BEN, card: 'sc_1' }
  assert.equal(believed(opened, fromPhone(BEN), card), true)
  assert.equal(believed({ ...opened, ofUser: KAI }, fromPhone(KAI), card), false, 'the owner cannot open their own card')
  assert.equal(believed(opened, fromMac(BEN, 'mac-9'), card), false)
  assert.equal(believed(opened, fromPhone(BEN), null), false)
})

test('readShareEvent keeps what it knows and drops what it does not', () => {
  assert.equal(readShareEvent({ event: 'agentJoined', ofUser: KAI }), null)
  assert.equal(readShareEvent({ event: 'somethingNew', ofUser: KAI }), null)
  assert.equal(readShareEvent({ event: 'agentShared' }), null)
  assert.equal(readShareEvent(null), null)
  const ev = readShareEvent({ event: 'agentShared', ofUser: KAI, card: 'sc_1', computerId: 'm', agents: [{ agent: 'a', name: 'A', level: 'bogus' }, { name: 'no agent id' }] })
  assert.deepEqual(ev?.agents, [{ agent: 'a', name: 'A', level: 'ask', line: null }])
})

let n = 0
const line = (event: ShareSystemEvent | null, ts: number, sealer = fromMac(), text = 'fallback'): ShareLine => ({ msgId: `m${++n}`, ts, sealer, event, text })

test('one card per share: a card arriving twice, or late, is the same card', () => {
  const first = line(shared(), 10)
  const again = line(shared({ token: 'fresh', expiresAt: 20_000 }), 30)
  const { cards, items } = foldShares([again, first])
  assert.equal(cards.size, 1)
  assert.equal(items.get(first.msgId)?.kind, 'card')
  assert.equal(items.get(again.msgId)?.kind, 'folded')
  assert.equal(cards.get('sc_1')?.token, 'fresh', 'a re-send carries the fresh invite')
  assert.equal(cards.get('sc_1')?.msgId, first.msgId)
})

test('a forged re-send of a card by another account or computer is plain text and changes nothing, even backdated', () => {
  const real = line(shared(), 10)
  // ts is the sender's say-so; the cloud's order is what folds.
  const otherAccount = { ...line(shared({ ofUser: BEN, token: 'evil', computerId: 'mac-9' }), 1, fromMac(BEN, 'mac-9')), order: 50 }
  const otherComputer = { ...line(shared({ token: 'evil2', computerId: 'mac-2' }), 1, fromMac(KAI, 'mac-2')), order: 60 }
  const stopped = { ...line({ event: 'shareStopped', ofUser: KAI, card: 'sc_1', agents: [{ agent: 'designer', name: 'Designer', level: 'ask' }] }, 5, fromMac()), order: 70 }
  const { cards, items } = foldShares([{ ...real, order: 10 }, otherAccount, otherComputer, stopped])
  const c = cards.get('sc_1')!
  assert.deepEqual([c.owner, c.computerId, c.token], [KAI, 'mac-1', 'tok'])
  assert.equal(items.get(otherAccount.msgId)?.kind, 'text')
  assert.equal(items.get(otherComputer.msgId)?.kind, 'text')
  assert.equal(cardStopped(c), true, 'the owner\'s later shareStopped still lands')
})

test('shareChanged moves the level and shareStopped stops it; both leave no line of their own', () => {
  const a = line(shared(), 10)
  const changed = line({ event: 'shareChanged', ofUser: KAI, card: 'sc_1', agents: [{ agent: 'designer', name: 'Designer', level: 'work' }] }, 20)
  const stopped = line({ event: 'shareStopped', ofUser: KAI, card: 'sc_1', agents: [{ agent: 'designer', name: 'Designer', level: 'work' }] }, 30)
  let { cards, items } = foldShares([a, changed])
  assert.equal(cards.get('sc_1')?.agents[0]?.level, 'work')
  assert.equal(ownerCardLine(cards.get('sc_1')!), 'You shared Designer · Can work')
  assert.equal(receiverCardLine('Kai', cards.get('sc_1')!), 'Kai shared Designer with you')
  ;({ cards, items } = foldShares([a, changed, stopped]))
  assert.equal(cardStopped(cards.get('sc_1')!), true)
  assert.equal(receiverCardLine('Kai', cards.get('sc_1')!), 'Kai stopped sharing Designer')
  assert.equal(items.get(stopped.msgId)?.kind, 'folded')
})

test('a share event that is not believed shows its fallback text, and does not touch the card', () => {
  const a = line(shared(), 10)
  const forged = line({ event: 'shareStopped', ofUser: KAI, card: 'sc_1', agents: [{ agent: 'designer', name: 'Designer', level: 'ask' }] }, 20, fromMac(KAI, 'mac-evil'))
  const phoneCard = line(shared({ card: 'sc_2' }), 25, fromPhone(KAI))
  const { cards, items } = foldShares([a, forged, phoneCard])
  assert.equal(cardStopped(cards.get('sc_1')!), false)
  assert.equal(items.get(forged.msgId)?.kind, 'text')
  assert.equal(items.get(phoneCard.msgId)?.kind, 'text')
  assert.equal(cards.has('sc_2'), false)
})

test('shareOpened sets the opened time once, only when it comes from the other account', () => {
  const a = line(shared(), 10)
  const own = line({ event: 'shareOpened', ofUser: KAI, card: 'sc_1' }, 15, fromPhone(KAI))
  const opened = line({ event: 'shareOpened', ofUser: BEN, card: 'sc_1' }, 20, fromPhone(BEN))
  const openedAgain = line({ event: 'shareOpened', ofUser: BEN, card: 'sc_1' }, 40, fromPhone(BEN))
  const { cards, items } = foldShares([a, own, opened, openedAgain])
  assert.equal(cards.get('sc_1')?.openedAt, 20)
  assert.equal(items.get(own.msgId)?.kind, 'text')
})

test('an event that names no card, and an unknown event, show their text; shareReopen is for the Mac and shows nothing', () => {
  const orphan = line({ event: 'shareOpened', ofUser: BEN, card: 'sc_missing' }, 5, fromPhone(BEN))
  const plain = line(null, 6, fromPhone(BEN))
  const reopen = line({ event: 'shareReopen', ofUser: BEN, card: 'sc_1' }, 7, fromPhone(BEN))
  const { items } = foldShares([orphan, plain, reopen])
  assert.equal(items.get(orphan.msgId)?.kind, 'text')
  assert.equal(items.get(plain.msgId)?.kind, 'text')
  assert.equal(items.get(reopen.msgId)?.kind, 'folded')
})

test('a card is usable only with a token, an invite and time left', () => {
  assert.equal(cardUsable({ token: 't', inviteId: 'i', expiresAt: 100 }, 50), true)
  assert.equal(cardUsable({ token: 't', inviteId: 'i', expiresAt: 100 }, 100), false)
  assert.equal(cardUsable({ token: null, inviteId: 'i', expiresAt: null }, 50), false)
  assert.equal(cardUsable({ token: 't', inviteId: null, expiresAt: null }, 50), false)
})

test('the host\'s refusal of a removed person is told apart from any other 400', () => {
  assert.deepEqual(removedRefusal({ status: 400, message: 'You removed Ben. Undo to share again.' }), { name: 'Ben' })
  assert.equal(removedRefusal({ status: 400, message: 'Not a contact.' }), null)
  assert.equal(removedRefusal({ status: 500, message: 'You removed Ben. Undo to share again.' }), null)
  assert.equal(removedRefusal(new Error('x')), null)
})

test('the signed-in line: the email, or only how it was made for a hidden Apple address', () => {
  assert.equal(signedInLine('ben@example.com'), 'Signed in as ben@example.com')
  assert.equal(signedInLine('abc123@privaterelay.appleid.com'), 'Signed in with Apple · email hidden')
  assert.equal(signedInLine(null), null)
})

test('an add by someone with no name has no word for them, and yours calls them "this person"', () => {
  assert.equal(addedYouLine('No name yet', 'link'), 'You were added as a contact · From your link')
  assert.equal(addedYouLine('No name yet', 'scan'), 'You were added as a contact · From your code')
  assert.equal(addedYouLine('Ben', 'link'), 'Ben added you · From your link')
  assert.equal(addedBackLine('No name yet', false), 'You were added back')
  assert.equal(addedBackLine('No name yet', true), 'You added this person back')
  assert.equal(addedBackLine('Ben', false), 'Ben added you back')
  assert.equal(youAddedLine('No name yet'), 'You added this person · now')
  assert.equal(youAddedLine('Ben'), 'You added Ben · now')
})

test('the fallback text of an add names the sender only when there is a name to say', () => {
  for (const none of [null, '', 'A guest', 'ben@example.com']) assert.equal(contactAddedText(none), 'You were added as a contact', String(none))
  assert.equal(contactAddedText('Ben'), 'Ben added you')
})
