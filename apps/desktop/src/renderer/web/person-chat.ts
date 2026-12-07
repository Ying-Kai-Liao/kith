import type { Contact, ContactDirectory, PcInboxItem, PcSend } from '../../shared/cloud-contract.gen.ts'
import type { CloudResult } from '../../shared/relay.ts'
import { b64url, fromText, randomBytes, text, unb64url, type Signer } from '../../shared/relay-core/crypto.ts'
import { open, seal, verifyBoxSig } from '../../shared/relay-core/pc.ts'
import type { ShareSystemEvent } from '../../shared/host-contract.gen.ts'
import { readShareEvent } from '../../shared/people-share.ts'
import { Observable } from '../lib/observable.ts'
import type { WebCloud } from './cloud.ts'
import type { BoxIdentity } from './keystore.ts'
import {
  emptyMeta, isSystem, type ContactMeta, type PersonChatHistory, type StoredItem, type StoredMessage, type SystemKind,
} from './person-chat-history.ts'
import { canSend, personRow, sortRows, type PersonRow } from './person-chat-view.ts'

/**
 * Person-to-person chat for the web client (phase4a-build.md §2-§5.2): the box key, the cloud, and this browser's own
 * history. The cloud holds a message sealed for at most 30 days; once this browser has written it to IndexedDB it acks,
 * never before. Nothing here reaches the owner's computer: Jasmine on the web talks to the cloud only.
 */

type PcCloud = Pick<WebCloud, 'listContacts' | 'sendPersonChat' | 'pcInbox' | 'pcAck' | 'endContact'>

export interface PersonChatDeps {
  cloud: PcCloud
  history: PersonChatHistory
  userId(): string | null
  signer(): Promise<Signer | null>
  /** The box key; null when this browser has no X25519 (the chat is then not offered, and this browser is no recipient). */
  box(): Promise<BoxIdentity | null>
  /** Registers this device (with its box key) before the first signed call. */
  ensureDevice(): Promise<CloudResult<unknown>>
  now?: () => number
  newMsgId?: () => string
  sleep?: (ms: number) => Promise<void>
  online?: () => boolean
  whenOnline?: () => Promise<void>
}

/** Three tries over about 20 s (spec 4.1): now, then after 4 s, then after 15 s. */
const RETRY_AFTER_MS = [0, 4_000, 15_000]
const MAX_RESEALS = 3
const ACK_BATCH = 90
const MAX_PAGES = 20

export type EndResult = 'ok' | 'stale' | 'error'

export class PersonChat extends Observable {
  /** False until `listContacts` has answered once; the People section stays hidden until then. */
  listed = false
  hasBox = false
  contacts: Contact[] = []
  private readonly items = new Map<string, StoredItem[]>()
  private readonly metas = new Map<string, ContactMeta>()
  private readonly inflight = new Set<string>()
  private syncing: Promise<void> | null = null
  private user: string | null = null

  private readonly d: PersonChatDeps
  constructor(deps: PersonChatDeps) {
    super()
    this.d = deps
  }

  private now = () => (this.d.now ?? Date.now)()
  private sleep = (ms: number) => (this.d.sleep ?? ((n: number) => new Promise<void>((r) => setTimeout(r, n))))(ms)

  /** The signed-in account this chat is read as; null before the first sync. */
  get me(): string | null {
    return this.user
  }

  /** Whether the section shows at all: the cloud answered and this browser can hold a box key (or has contacts to explain). */
  get visible(): boolean {
    return this.listed && this.contacts.length > 0
  }

  /** Forgets everything in memory (sign-out or another account). The stored history is the keystore's to wipe. */
  reset() {
    this.listed = false
    this.hasBox = false
    this.contacts = []
    this.items.clear()
    this.metas.clear()
    this.inflight.clear()
    this.user = null
    this.changed()
  }

  rows(): PersonRow[] {
    return sortRows(
      this.contacts
        .filter((c) => !this.metas.get(c.contactId)?.deleted)
        .map((c) => personRow(c, this.items.get(c.contactId) ?? [], this.metas.get(c.contactId)?.readThrough ?? 0)),
    )
  }

  contact(contactId: string): Contact | undefined {
    return this.contacts.find((c) => c.contactId === contactId)
  }

  thread(contactId: string): StoredItem[] {
    return this.items.get(contactId) ?? []
  }

  draft(contactId: string): string {
    return this.metas.get(contactId)?.draft ?? ''
  }

  // ---- sync: contacts, then the inbox ----

  /** Called on load, on focus and on an interval. One run at a time; a call during a run joins it. */
  sync(): Promise<void> {
    this.syncing ??= this.run().finally(() => void (this.syncing = null))
    return this.syncing
  }

  private async run(): Promise<void> {
    const user = this.d.userId()
    if (!user) return
    if (this.user !== user) this.reset()
    this.user = user
    const device = await this.d.ensureDevice()
    if (!device.ok) return
    this.hasBox = !!(await this.d.box().catch(() => null))
    if (!(await this.refresh())) return
    if (this.hasBox) await this.collect()
  }

  /** Re-reads the contacts and folds them into the stored history (notices, ended and added-back lines). */
  private async refresh(): Promise<boolean> {
    const user = this.user
    if (!user) return false
    const res = await this.d.cloud.listContacts()
    if (!res.ok) return false
    this.contacts = res.value.contacts
    for (const c of this.contacts) await this.fold(user, c)
    this.listed = true
    this.changed()
    return true
  }

  private async load(user: string, contactId: string): Promise<{ meta: ContactMeta; fresh: boolean }> {
    const have = this.metas.get(contactId)
    if (have) return { meta: have, fresh: false }
    const stored = await this.d.history.meta(user, contactId)
    const meta = stored ?? emptyMeta(this.now())
    this.metas.set(contactId, meta)
    const items = await this.d.history.list(user, contactId)
    // A send that was in flight when the tab closed never reached the cloud for certain: "Not sent · Retry" on return.
    for (const i of items) {
      if (!isSystem(i) && (i.state === 'sending' || i.state === 'waiting') && !this.inflight.has(i.msgId)) {
        i.state = 'failed'
        i.failure = 'retry'
        await this.d.history.put(user, i)
      }
    }
    this.items.set(contactId, items)
    return { meta, fresh: !stored }
  }

  private async addSystem(user: string, contactId: string, msgId: string, system: SystemKind, ts: number, platform?: string) {
    const item = { msgId, contactId, system, ts, ...(platform ? { platform } : {}) }
    if (await this.d.history.putIfAbsent(user, item)) this.insert(contactId, item)
  }

  private insert(contactId: string, item: StoredItem) {
    const list = [...(this.items.get(contactId) ?? []), item].sort((a, b) => a.ts - b.ts || (a.msgId < b.msgId ? -1 : 1))
    this.items.set(contactId, list)
  }

  private async fold(user: string, c: Contact): Promise<void> {
    const { meta } = await this.load(user, c.contactId)
    const dir = c.directory
    if (dir) {
      const keys: Record<string, string[]> = { ...meta.senderKeys }
      for (const [uid, k] of [...dir.devices.map((d) => [d.userId, d.key] as const), ...dir.computers.map((m) => [m.userId, m.signKey] as const)]) {
        keys[uid] = [...new Set([...(keys[uid] ?? []), k])]
      }
      meta.senderKeys = keys
      meta.computers = { ...meta.computers, ...Object.fromEntries(dir.computers.map((m) => [m.signKey, m.computerId])) }
      const theirs = [
        ...dir.devices.filter((d) => d.userId === c.other.userId).map((d) => ({ id: d.key, kind: 'newDevice' as const, platform: d.platform, at: d.addedAt })),
        ...dir.computers.filter((m) => m.userId === c.other.userId).map((m) => ({ id: `computer:${m.computerId}`, kind: 'newComputer' as const, platform: 'macos', at: this.now() })),
      ]
      // The first listing is the baseline; only what appears after it is a notice (spec 4.6). Their own device list never makes a line for yours.
      if (meta.wasLive !== null || meta.seen.length > 0) {
        for (const t of theirs) if (!meta.seen.includes(t.id) && !meta.deleted) await this.addSystem(user, c.contactId, `sys:dev:${t.id}`, t.kind, t.at, t.platform)
      }
      meta.seen = [...new Set([...meta.seen, ...theirs.map((t) => t.id)])]
    }
    if (!c.live && meta.endedEpoch !== c.epoch) {
      if (!meta.deleted) {
        const kind: SystemKind = c.endedBy === 'me' ? 'removedByMe' : c.endedBy === 'them' ? 'removedByThem' : 'removedBySystem'
        await this.addSystem(user, c.contactId, `sys:end:${c.epoch}`, kind, c.endedAt ?? this.now())
      }
      meta.endedEpoch = c.epoch
    }
    if (c.live && meta.wasLive === false) {
      meta.deleted = false
      await this.addSystem(user, c.contactId, `sys:back:${c.epoch}`, 'addedBack', this.now())
    }
    meta.wasLive = c.live
    await this.d.history.saveMeta(user, c.contactId, meta)
  }

  // ---- collect: write, then ack ----

  private async collect(): Promise<void> {
    const user = this.user
    const signer = await this.d.signer()
    const box = await this.d.box().catch(() => null)
    if (!user || !signer || !box) return
    const mine = b64url(signer.publicKey)
    const inbox: PcInboxItem[] = []
    let after: string | null = null
    for (let page = 0; page < MAX_PAGES; page++) {
      const res = await this.d.cloud.pcInbox(after)
      if (!res.ok) return
      inbox.push(...res.value.messages)
      after = res.value.next ?? null
      if (!after) break
    }
    const written: string[] = []
    for (const item of inbox) {
      const c = this.contact(item.contactId)
      if (!c) continue // not listed yet: it stays queued for the next run
      const { meta } = await this.load(user, item.contactId)
      try {
        // A chat the person deleted from this browser is not kept again; the message is still collected so the queue drains.
        if (!(meta.deleted && !c.live)) {
          const stored = await this.read(item, user, mine, box, meta)
          if (await this.d.history.putIfAbsent(user, stored)) this.insert(item.contactId, stored)
        }
        written.push(item.msgId)
      } catch {
        // Not written: not acked. It comes back next time.
      }
    }
    // Every write above has finished: only now does the cloud get to drop its copy.
    for (let i = 0; i < written.length; i += ACK_BATCH) {
      const res = await this.d.cloud.pcAck(written.slice(i, i + ACK_BATCH))
      if (!res.ok) break
    }
    this.changed()
  }

  /** Opens one message. A message that cannot be opened is kept as `bad`, never thrown, so one bad row cannot block the queue. */
  private async read(item: PcInboxItem, user: string, myKey: string, box: BoxIdentity, meta: ContactMeta): Promise<StoredMessage> {
    const base = { msgId: item.msgId, contactId: item.contactId, epoch: item.epoch, mine: item.senderUserId === user }
    const bad: StoredMessage = { ...base, text: null, ts: item.createdAt, state: 'bad' }
    const [ct, sig, epk, wrap, rhash] = [item.ct, item.sig, item.epk, item.wrap, item.recipientsHash].map((s) => unb64url(s))
    if (!ct || !sig || !epk || !wrap || !rhash) return bad
    try {
      const plain = await open({
        r: myKey,
        boxSecret: box.secret,
        envelope: { contactId: item.contactId, epoch: item.epoch, msgId: item.msgId, senderKey: item.senderKey, ct, sig, rhash, recipients: [{ r: myKey, epk, wrap }] },
        directory: meta.senderKeys[item.senderUserId] ?? [],
      })
      const body = JSON.parse(fromText(plain)) as { v?: unknown; text?: unknown; ts?: unknown; system?: unknown }
      if (body.v !== 1 || typeof body.text !== 'string') return bad
      const share = readShareEvent(body.system)
      // Which computer sealed it (the sender key is a computer's sign key, not a device's): the card's trust needs it.
      const sealer = { userId: item.senderUserId, computerId: meta.computers?.[item.senderKey] ?? null }
      return { ...base, text: body.text, ts: typeof body.ts === 'number' ? body.ts : item.createdAt, state: 'ok', at: item.createdAt, ...(share ? { share, sealer } : {}) }
    } catch {
      return bad
    }
  }

  // ---- opening a chat ----

  async markRead(contactId: string): Promise<void> {
    const user = this.user
    const meta = this.metas.get(contactId)
    if (!user || !meta) return
    const newest = this.thread(contactId).reduce((n, i) => (!isSystem(i) && !i.mine ? Math.max(n, i.ts) : n), meta.readThrough)
    if (newest === meta.readThrough) return
    meta.readThrough = newest
    await this.d.history.saveMeta(user, contactId, meta)
    this.changed()
  }

  async setDraft(contactId: string, draft: string): Promise<void> {
    const user = this.user
    const meta = this.metas.get(contactId)
    if (!user || !meta || meta.draft === draft) return
    meta.draft = draft
    await this.d.history.saveMeta(user, contactId, meta)
  }

  // ---- sending (spec 4.1) ----

  private mark(contactId: string, msgId: string, patch: Partial<StoredMessage>): Promise<void> {
    const list = this.items.get(contactId) ?? []
    const at = list.findIndex((i) => i.msgId === msgId)
    const cur = list[at]
    if (!cur || isSystem(cur)) return Promise.resolve()
    const next: StoredMessage = { ...cur, ...patch }
    if (next.state !== 'failed') delete next.failure
    list[at] = next
    this.changed()
    return this.user ? this.d.history.put(this.user, next) : Promise.resolve()
  }

  /** Sends the text. Resolves when the message is sent or has failed; the thread shows which. False when it was not accepted to send at all. */
  async send(contactId: string, body: string): Promise<boolean> {
    const user = this.user
    const c = this.contact(contactId)
    if (!user || !c?.live || !this.hasBox || !canSend(body) || this.d.userId() !== user) return false
    const msgId = this.d.newMsgId?.() ?? `pm_${b64url(randomBytes(16))}`
    const stored: StoredMessage = { msgId, contactId, epoch: c.epoch, mine: true, text: body, ts: this.now(), state: 'sending' }
    this.inflight.add(msgId)
    await this.d.history.put(user, stored)
    this.insert(contactId, stored)
    this.changed()
    try {
      await this.deliver(contactId, msgId, body, stored.ts)
    } finally {
      this.inflight.delete(msgId)
    }
    return true
  }

  private async sealFor(c: Contact, msgId: string, body: string, ts: number, signer: Signer, system?: ShareSystemEvent): Promise<PcSend> {
    const dir: ContactDirectory | null | undefined = c.directory
    if (!dir) throw new Error('no directory')
    const recipients: { r: string; boxPub: Uint8Array }[] = []
    for (const dev of dir.devices) {
      const signPub = unb64url(dev.key)
      const boxPub = unb64url(dev.boxKey)
      const sig = unb64url(dev.boxSig)
      // A box key its own device never signed is not sealed to (the cloud is only the directory, §3).
      if (!signPub || !boxPub || !sig || !verifyBoxSig(signPub, dev.userId, boxPub, sig)) throw new Error('box key not vouched for')
      recipients.push({ r: dev.key, boxPub })
    }
    for (const m of dir.computers) {
      const boxPub = unb64url(m.boxKey)
      if (!boxPub) throw new Error('bad computer key')
      recipients.push({ r: `computer:${m.computerId}`, boxPub })
    }
    const env = await seal({ signer, contactId: c.contactId, epoch: c.epoch, msgId, plaintext: text(JSON.stringify({ v: 1, text: body, ts, ...(system ? { system } : {}) })), recipients })
    return { msgId, epoch: c.epoch, ct: b64url(env.ct), sig: b64url(env.sig), recipients: env.recipients.map((r) => ({ key: r.r, epk: b64url(r.epk), wrap: b64url(r.wrap) })) }
  }

  private async deliver(contactId: string, msgId: string, body: string, ts: number, system?: ShareSystemEvent): Promise<void> {
    const fail = (failure: 'retry' | 'removed') => this.mark(contactId, msgId, { state: 'failed', failure })
    const signer = await this.d.signer()
    if (!signer) return void (await fail('retry'))
    // The sealed body is kept across network retries: the same bytes are an idempotent resend (same msgId, same sig).
    let sealed: PcSend | null = null
    let tries = 0
    let reseals = 0
    for (;;) {
      const c = this.contact(contactId)
      if (!c?.live) return void (await fail('removed'))
      if (!sealed) {
        try {
          sealed = await this.sealFor(c, msgId, body, ts, signer, system)
        } catch {
          return void (await fail('retry'))
        }
      }
      const res = await this.d.cloud.sendPersonChat(contactId, sealed)
      if (!res.ok) {
        const e = res.error
        if (e.status === 0 || e.status >= 500 || e.status === 429) {
          if (this.d.online && !this.d.online()) {
            await this.mark(contactId, msgId, { state: 'waiting' })
            await this.d.whenOnline?.()
            await this.mark(contactId, msgId, { state: 'sending' })
            continue
          }
          tries++
          if (tries >= RETRY_AFTER_MS.length) return void (await fail('retry'))
          await this.sleep(RETRY_AFTER_MS[tries]!)
          continue
        }
        return void (await fail('retry'))
      }
      const out = res.value
      switch (out.status) {
        case 'ok':
        case 'duplicate':
          await this.mark(contactId, msgId, { state: 'ok' })
          return
        case 'contactEnded':
          await fail('removed')
          await this.refresh()
          return
        case 'staleEpoch':
        case 'recipientsChanged':
          if (++reseals > MAX_RESEALS) return void (await fail('retry'))
          // Re-read (or take the fresh directory the answer carries) and seal again, still "Sending".
          if (out.status === 'recipientsChanged' && out.directory) c.directory = out.directory
          else if (!(await this.refresh())) return void (await fail('retry'))
          sealed = null
          continue
        default:
          return void (await fail('retry'))
      }
    }
  }

  /**
   * A sealed message whose `system` slot carries a share event (shareOpened, shareReopen, contactAdded), with the words an
   * app that doesn't know the event shows. A message of the chat like any other; only the thread draws it differently.
   * True when the cloud has it. A failed one is dropped, since the caller decides whether to say it again.
   */
  async sendEvent(contactId: string, body: string, system: ShareSystemEvent): Promise<boolean> {
    const user = this.user
    const c = this.contact(contactId)
    if (!user || !c?.live || !this.hasBox || this.d.userId() !== user) return false
    const msgId = this.d.newMsgId?.() ?? `pm_${b64url(randomBytes(16))}`
    const stored: StoredMessage = { msgId, contactId, epoch: c.epoch, mine: true, text: body, ts: this.now(), state: 'sending', share: system, sealer: { userId: user, computerId: null } }
    this.inflight.add(msgId)
    await this.d.history.put(user, stored)
    this.insert(contactId, stored)
    this.changed()
    try {
      await this.deliver(contactId, msgId, body, stored.ts, system)
    } finally {
      this.inflight.delete(msgId)
    }
    const done = this.thread(contactId).find((i) => i.msgId === msgId)
    if (done && !isSystem(done) && done.state === 'ok') return true
    await this.deleteMessage(contactId, msgId)
    return false
  }

  /** "Try Again": a failed message is sent as a new one (a new id), since the first never reached the cloud for certain. */
  async tryAgain(contactId: string, msgId: string): Promise<void> {
    const cur = this.thread(contactId).find((i) => i.msgId === msgId)
    if (!cur || isSystem(cur) || cur.state !== 'failed' || cur.failure === 'removed' || cur.text === null) return
    await this.deleteMessage(contactId, msgId)
    await this.send(contactId, cur.text)
  }

  /** "Delete" on a failed message: from this browser only, it never reached the cloud. */
  async deleteMessage(contactId: string, msgId: string): Promise<void> {
    const cur = this.thread(contactId).find((i) => i.msgId === msgId)
    if (!this.user || !cur || isSystem(cur) || cur.state !== 'failed') return
    this.items.set(contactId, this.thread(contactId).filter((i) => i.msgId !== msgId))
    await this.d.history.remove(this.user, contactId, msgId)
    this.changed()
  }

  // ---- ending and deleting ----

  /** The owner route. Tapped twice, the second answer is `alreadyEnded`, which is as good as done. */
  async end(contactId: string): Promise<EndResult> {
    const c = this.contact(contactId)
    if (!c || !c.live) return 'ok'
    const res = await this.d.cloud.endContact(contactId, c.epoch)
    if (!res.ok) return 'error'
    const status = res.value.status
    await this.refresh()
    if (status === 'staleEpoch') return 'stale'
    return status === 'ok' || status === 'alreadyEnded' ? 'ok' : 'error'
  }

  /** Removes a read-only chat from this browser. It comes back, empty, if the contact is made live again. */
  async deleteChat(contactId: string): Promise<void> {
    const user = this.user
    const c = this.contact(contactId)
    const meta = this.metas.get(contactId)
    if (!user || !c || c.live || !meta) return
    await this.d.history.clear(user, contactId)
    meta.deleted = true
    await this.d.history.saveMeta(user, contactId, meta)
    this.items.set(contactId, [])
    this.changed()
  }
}
