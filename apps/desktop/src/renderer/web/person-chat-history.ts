import type { ShareSystemEvent } from '../../shared/host-contract.gen.ts'
import type { Sealer } from '../../shared/people-share.ts'
import type { Kv } from './keystore.ts'

/**
 * What this browser keeps of a person chat, in IndexedDB (store `pc`), per signed-in user and contact. It is this
 * browser's own copy: clearing site data removes it, and a browser that joined later has nothing older (the spec says
 * so in the thread). One row per message, so two tabs writing at once never overwrite each other's rows.
 */

export type MessageState =
  /** Read from the cloud, or sent and accepted. */
  | 'ok'
  /** A message that could not be opened. Kept (and acked) so one bad row never blocks the queue. */
  | 'bad'
  | 'sending'
  | 'waiting'
  | 'failed'

export type SystemKind = 'removedByMe' | 'removedByThem' | 'removedBySystem' | 'addedBack' | 'newDevice' | 'newComputer'

export interface StoredMessage {
  msgId: string
  contactId: string
  epoch: number
  mine: boolean
  /** Null for a message that could not be read. */
  text: string | null
  /** The sender's clock for a message they wrote, else the cloud's; the sort key. */
  ts: number
  state: MessageState
  /** Why a failed message failed: `retry` may be tried again, `removed` never can. */
  failure?: 'retry' | 'removed'
  /** When the cloud took a message written by someone else: share events fold in this order, never the sender's `ts`. */
  at?: number
  /** A share event the sealed body carried (agentShared, shareOpened, contactAdded, ...). Whether it is believed is decided when the thread is drawn. */
  share?: ShareSystemEvent
  /** Who sealed it: the account, and the computer when the sender key was `computer:<id>`. Needed to believe `share`. */
  sealer?: Sealer
}

export interface StoredSystem {
  msgId: string
  contactId: string
  system: SystemKind
  ts: number
  /** Platform word of a new device (`ios`, `macos`, ...). */
  platform?: string
}

export type StoredItem = StoredMessage | StoredSystem
export const isSystem = (i: StoredItem): i is StoredSystem => 'system' in i

export interface ContactMeta {
  /** First time this browser saw the contact. */
  firstSeenAt: number
  /** Device keys and computers of the other account seen so far (a notice is made for what is new). */
  seen: string[]
  /** Every sender key of each account ever listed (by user id), so a message from a device the directory has since dropped still opens. */
  senderKeys: Record<string, string[]>
  /** Whether the last listing had the contact live; a flip from ended to live is an add-back. */
  wasLive: boolean | null
  /** The epoch whose end already has its system line. */
  endedEpoch: number | null
  /** The person deleted the chat from this browser; it stays hidden until the contact is live again. */
  deleted: boolean
  readThrough: number
  draft: string
  /** Sign key of each computer of both accounts ever listed -> its id, so a message sealed by a computer says which one. */
  computers?: Record<string, string>
}

export const emptyMeta = (now: number): ContactMeta => ({ firstSeenAt: now, seen: [], senderKeys: {}, wasLive: null, endedEpoch: null, deleted: false, readThrough: 0, draft: '' })

export class PersonChatHistory {
  private readonly kv: Kv
  constructor(kv: Kv) {
    this.kv = kv
  }

  private slot = (userId: string, contactId: string, msgId: string) => `${userId}/m/${contactId}/${msgId}`
  private metaSlot = (userId: string, contactId: string) => `${userId}/meta/${contactId}`

  /** Writes the row only if there is none: a message arriving twice (own send, then the inbox copy) keeps the first. */
  async putIfAbsent(userId: string, item: StoredItem): Promise<boolean> {
    const slot = this.slot(userId, item.contactId, item.msgId)
    if ((await this.kv.get('pc', slot)) !== undefined) return false
    await this.kv.put('pc', slot, item)
    return true
  }

  async put(userId: string, item: StoredItem): Promise<void> {
    await this.kv.put('pc', this.slot(userId, item.contactId, item.msgId), item)
  }

  async get(userId: string, contactId: string, msgId: string): Promise<StoredItem | undefined> {
    return (await this.kv.get('pc', this.slot(userId, contactId, msgId))) as StoredItem | undefined
  }

  async remove(userId: string, contactId: string, msgId: string): Promise<void> {
    await this.kv.delete('pc', this.slot(userId, contactId, msgId))
  }

  /** The whole thread, oldest first. */
  async list(userId: string, contactId: string): Promise<StoredItem[]> {
    const prefix = `${userId}/m/${contactId}/`
    const out: StoredItem[] = []
    for (const slot of await this.kv.keys('pc')) {
      if (!slot.startsWith(prefix)) continue
      const v = (await this.kv.get('pc', slot)) as StoredItem | undefined
      if (v) out.push(v)
    }
    return out.sort((a, b) => a.ts - b.ts || (a.msgId < b.msgId ? -1 : 1))
  }

  async clear(userId: string, contactId: string): Promise<void> {
    const prefix = `${userId}/m/${contactId}/`
    for (const slot of await this.kv.keys('pc')) if (slot.startsWith(prefix)) await this.kv.delete('pc', slot)
  }

  async meta(userId: string, contactId: string): Promise<ContactMeta | null> {
    return ((await this.kv.get('pc', this.metaSlot(userId, contactId))) as ContactMeta | undefined) ?? null
  }

  async saveMeta(userId: string, contactId: string, meta: ContactMeta): Promise<void> {
    await this.kv.put('pc', this.metaSlot(userId, contactId), meta)
  }
}
