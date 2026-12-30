import assert from 'node:assert/strict'
import { webcrypto } from 'node:crypto'
import { test } from 'node:test'
import type { Contact, PcInboxItem } from '../../shared/cloud-contract.gen.ts'
import { b64url, signerFromSeed, text } from '../../shared/relay-core/crypto.ts'
import { makeBoxSig, seal } from '../../shared/relay-core/pc.ts'
import type { Kv, Store } from './keystore.ts'
import { PersonChat, type PersonChatDeps } from './person-chat.ts'
import { PersonChatHistory, type StoredMessage } from './person-chat-history.ts'
import { canRemove, composerMode, counterText, deleteChatMessage, failureCaption, nameOf, personRow, removeChatDialog, systemText, threadEntries } from './person-chat-view.ts'

const subtle = webcrypto.subtle as unknown as SubtleCrypto

function memoryKv(onPut?: (key: string) => void): Kv {
  const maps = new Map<Store, Map<string, unknown>>()
  const of = (s: Store) => maps.get(s) ?? maps.set(s, new Map()).get(s)!
  return {
    get: async (s, k) => of(s).get(k),
    put: async (s, k, v) => {
      onPut?.(k)
      of(s).set(k, v)
    },
    delete: async (s, k) => void of(s).delete(k),
    keys: async (s) => [...of(s).keys()],
  }
}

const ME = 'user_me'
const THEM = 'user_them'
const mine = signerFromSeed(new Uint8Array(32).fill(1))
const theirs = signerFromSeed(new Uint8Array(32).fill(2))
const CONTACT = 'ct_AAECAwQFBgcICQoLDA0ODw'
const MSG = 'pm_AAAAAAAAAAAAAAAAAAAAAA'

async function setup(contactPatch: Partial<Contact> = {}, putHook?: (key: string) => void, withSender = true, bodyExtra: Record<string, unknown> = {}, computerOf: string | null = null) {
  const pair = (await subtle.generateKey({ name: 'X25519' }, false, ['deriveBits'])) as CryptoKeyPair
  const boxPub = new Uint8Array(await subtle.exportKey('raw', pair.publicKey))
  const myKey = b64url(mine.publicKey)
  const theirKey = b64url(theirs.publicKey)
  const contact: Contact = {
    contactId: CONTACT, other: { userId: THEM, name: 'Kai' }, role: 'invitee', epoch: 1, base: 1, live: true,
    directory: {
      devices: [
        { userId: ME, key: myKey, boxKey: b64url(boxPub), boxSig: b64url(await makeBoxSig(mine, ME, boxPub)), platform: 'web', name: 'x', addedAt: 1 },
        ...(withSender ? [{ userId: THEM, key: theirKey, boxKey: 'x', boxSig: 'x', platform: 'ios', name: 'y', addedAt: 1 }] : []),
      ],
      computers: computerOf ? [{ userId: THEM, computerId: computerOf, signKey: theirKey, boxKey: 'x' }] : [],
    },
    ...contactPatch,
  }
  const env = await seal({ signer: theirs, contactId: CONTACT, epoch: 1, msgId: MSG, plaintext: text(JSON.stringify({ v: 1, text: 'hi', ts: 1_000, ...bodyExtra })), recipients: [{ r: myKey, boxPub }] })
  const item: PcInboxItem = {
    msgId: MSG, contactId: CONTACT, epoch: 1, senderUserId: THEM, senderKey: theirKey, ct: b64url(env.ct), sig: b64url(env.sig),
    epk: b64url(env.recipients[0]!.epk), wrap: b64url(env.recipients[0]!.wrap), recipientsHash: b64url(env.rhash), createdAt: 2_000,
  }
  const log: string[] = []
  const history = new PersonChatHistory(memoryKv((k) => {
    putHook?.(k)
    log.push(`put ${k}`)
  }))
  const cloud = {
    listContacts: async () => ({ ok: true as const, value: { contacts: [contact] } }),
    pcInbox: async () => ({ ok: true as const, value: { messages: [item], next: null } }),
    pcAck: async (ids: string[]) => {
      log.push(`ack ${ids.join(',')}`)
      return { ok: true as const, value: {} }
    },
    sendPersonChat: async () => ({ ok: false as const, error: { status: 0, code: 'unreachable', message: null } }),
    endContact: async () => ({ ok: false as const, error: { status: 0, code: 'unreachable', message: null } }),
  }
  const deps: PersonChatDeps = {
    cloud: cloud as unknown as PersonChatDeps['cloud'], history, userId: () => ME, signer: async () => mine,
    box: async () => ({ secret: pair.privateKey, pub: boxPub }), ensureDevice: async () => ({ ok: true, value: {} }),
  }
  return { chat: new PersonChat(deps), log }
}

test('a message is written to history first and acked only afterwards', async () => {
  const { chat, log } = await setup()
  await chat.sync()
  const wrote = log.findIndex((l) => l.startsWith(`put ${ME}/m/${CONTACT}/${MSG}`))
  const acked = log.findIndex((l) => l === `ack ${MSG}`)
  assert.ok(wrote >= 0, 'the message was written')
  assert.ok(acked > wrote, `ack comes after the write: ${log.join(' | ')}`)
  const thread = chat.thread(CONTACT)
  const message = thread.find((i) => i.msgId === MSG)
  assert.equal((message as { text: string }).text, 'hi')
})

test('a message that could not be written is not acked', async () => {
  const { chat, log } = await setup({}, (k) => {
    if (k.includes(`/m/${CONTACT}/${MSG}`)) throw new Error('disk full')
  })
  await chat.sync()
  assert.equal(log.some((l) => l.startsWith('ack')), false)
})

test('an unreadable message is kept as a system line and acked', async () => {
  // The sender's key is not in the directory the contact lists: the message cannot be opened.
  const { chat, log } = await setup({}, undefined, false)
  await chat.sync()
  assert.ok(log.includes(`ack ${MSG}`))
  const entries = threadEntries(chat.thread(CONTACT), chat.contact(CONTACT)!, Date.now())
  assert.ok(entries.some((e) => e.kind === 'system' && e.text === "A message couldn't be read"))
})

test('a removed contact has no composer, cannot be sent to, and the removal is in the thread', async () => {
  const { chat } = await setup({ live: false, endedBy: 'them', endedAt: 5_000, directory: null })
  await chat.sync()
  const c = chat.contact(CONTACT)!
  assert.equal(composerMode(c).kind, 'readOnly')
  assert.equal(await chat.send(CONTACT, 'hello'), false)
  const texts = threadEntries(chat.thread(CONTACT), c, Date.now()).flatMap((e) => (e.kind === 'system' ? [e.text] : []))
  assert.ok(texts.includes('Kai removed you'))
  assert.equal(composerMode({ ...c, live: true }).kind, 'compose')
})

test('the counter shows from 3,800 characters', () => {
  assert.equal(counterText(3799), null)
  assert.equal(counterText(3800), '200 left')
  assert.equal(counterText(4000), '0 left')
})

test('a sealed share event is kept with the computer that sealed it, so the thread can believe it', async () => {
  const system = { event: 'agentShared', ofUser: THEM, card: 'sc_1', computerId: 'mac-1', agents: [{ agent: 'designer', name: 'Designer', level: 'ask' }] }
  const { chat } = await setup({}, undefined, false, { system }, 'mac-1')
  await chat.sync()
  const entries = threadEntries(chat.thread(CONTACT), chat.contact(CONTACT)!, Date.now(), ME)
  assert.ok(entries.some((e) => e.kind === 'card' && e.card.card === 'sc_1' && !e.mine))
})

test('the same event from a key that is not that computer shows its words, not a card', async () => {
  const system = { event: 'agentShared', ofUser: THEM, card: 'sc_1', computerId: 'mac-OTHER', agents: [{ agent: 'designer', name: 'Designer', level: 'ask' }] }
  const { chat } = await setup({}, undefined, false, { system }, 'mac-1')
  await chat.sync()
  const entries = threadEntries(chat.thread(CONTACT), chat.contact(CONTACT)!, Date.now(), ME)
  assert.equal(entries.some((e) => e.kind === 'card'), false)
  assert.ok(entries.some((e) => e.kind === 'message' && e.message.text === 'hi'))
})

test('Remove is offered to either side of a live contact, whoever added whom', () => {
  const base: Contact = { contactId: CONTACT, other: { userId: THEM, name: 'Kai' }, role: 'invitee', epoch: 1, base: 1, live: true }
  assert.equal(canRemove(base), true)
  assert.equal(canRemove({ ...base, role: 'inviter' }), true)
  assert.equal(canRemove({ ...base, live: false }), false)
})

test('a deleted account reads as one, and nothing says they removed you', () => {
  const gone: Contact = { contactId: CONTACT, other: { userId: THEM, name: null }, role: 'invitee', epoch: 1, base: 1, live: false, endedBy: 'system' }
  assert.equal(nameOf(gone), 'Deleted account')
  assert.equal(failureCaption({ failure: 'removed' } as StoredMessage, gone), 'Not sent · This chat has ended')
  assert.equal(systemText({ msgId: 's', contactId: gone.contactId, system: 'removedBySystem', ts: 1 }, gone), 'This chat has ended')
  assert.equal(personRow(gone, [], 0).line, 'Chat ended')
})

test('a failed send says who removed by endedBy, not by role', () => {
  const base: Contact = { contactId: CONTACT, other: { userId: THEM, name: 'Kai' }, role: 'invitee', epoch: 1, base: 1, live: false }
  const m = { failure: 'removed' } as StoredMessage
  assert.equal(failureCaption(m, { ...base, endedBy: 'me' }), 'Not sent · Kai was removed')
  assert.equal(failureCaption(m, { ...base, endedBy: 'them', role: 'inviter' }), 'Not sent · Kai removed you')
})

test('a chat with someone with no name says "No name yet" only as their name, and "this person" inside a line', () => {
  const base: Contact = { contactId: CONTACT, other: { userId: THEM, name: null }, role: 'invitee', epoch: 1, base: 1, live: true }
  const ended = (endedBy: 'me' | 'them'): Contact => ({ ...base, live: false, endedBy })
  const sys = (system: 'removedByMe' | 'removedByThem' | 'addedBack' | 'newDevice' | 'newComputer') => ({ msgId: 's', contactId: CONTACT, system, ts: 1, platform: 'macos' })
  const m = { failure: 'removed' } as StoredMessage
  assert.equal(personRow(base, [], 0).name, 'No name yet')
  const lines = [
    systemText(sys('removedByMe'), base), systemText(sys('removedByThem'), base), systemText(sys('newDevice'), base), systemText(sys('newComputer'), base),
    systemText(sys('addedBack'), base), systemText(sys('addedBack'), { ...base, role: 'inviter' }),
    failureCaption(m, ended('me')), failureCaption(m, ended('them')),
    (composerMode(ended('me')) as { text: string }).text,
    personRow(ended('me'), [], 0).line, personRow(ended('them'), [], 0).line,
    deleteChatMessage(base), ...Object.values(removeChatDialog(base)),
  ]
  assert.deepEqual(lines, [
    'You removed this person', 'This person removed you', 'This person added a new device: Mac', 'This person added a computer: Mac',
    'You were added back', 'You added this person back',
    'Not sent · This person was removed', 'Not sent · This person removed you',
    "This person can't message you.",
    'You removed this person', 'This person removed you',
    "It's removed from this browser. This person's copy stays with this person.",
    'Remove this person?', "This person can't use your agents or message you. Messages already on this person's devices stay there.",
    "Couldn't remove this person. Check your connection and try again.",
  ])
})
