import type { CodeOwner, Contact, ContactAddVia, MyCode } from '../../shared/cloud-contract.gen.ts'
import { NO_NAME, ownerName } from '../../shared/person-name.ts'
import { ADD_FAILED_LINE, NOT_FOUND_LINE, NOT_LINK_LINE, OWN_CODE_LINE, isCode, readContactLink } from '../../shared/people-share.ts'
import { Observable } from '../lib/observable.ts'
import { cacheMyCode, cachedMyCode } from './my-code-cache.ts'

/** What Add people asks of the cloud and of the app around it; the real ones are in people-cloud.ts, fakes in tests and the demo. */
export interface AddPeopleDeps {
  myCode(): Promise<MyCode>
  resetMyCode(): Promise<MyCode>
  lookupCode(code: string): Promise<CodeOwner>
  /** `epoch` is never sent: a pair someone removed stays removed until the other side's fresh start. */
  addContact(code: string, via: ContactAddVia): Promise<Contact>
  /** The account's contacts as the cloud has them; used to tell a pair that was already live. */
  contacts(): Promise<Contact[]>
  myUserId(): string | null
  signedIn(): boolean
  /**
   * After a new contact, the sealed `contactAdded` message ("<name> added you · From your link"). Best effort: the add
   * stands whether or not it reaches the other side. Absent where this app has no box key to seal with (the Mac app).
   */
  announce?(contact: Contact, via: ContactAddVia): Promise<void>
}

export interface CodePerson {
  userId: string
  name: string | null
}

export type AddPhase =
  | { kind: 'idle' }
  | { kind: 'working' }
  /** A link was pasted while signed out: it waits for the sign-in. */
  | { kind: 'waiting'; code: string }
  /** Add <name> or Cancel. */
  | { kind: 'confirm'; person: CodePerson }
  | { kind: 'added'; person: CodePerson; contactId: string }
  /** One neutral line. */
  | { kind: 'line'; text: string }

/** The name on the card of a looked-up person; a sentence about them goes through `calledName`. */
export const displayName = (p: CodePerson) => ownerName(p.name) ?? NO_NAME

const failure = (e: unknown): string => {
  const x = e as { status?: number; code?: string; message?: string | null } | null
  if (x?.status === 404) return NOT_FOUND_LINE
  if (x?.code === 'rateLimited' && x.message) return x.message
  return ADD_FAILED_LINE
}

/** The Add people sheet: this account's code to show, and what happens when a pasted link is opened (the confirm card comes first). */
export class AddPeopleModel extends Observable {
  phase: AddPhase = { kind: 'idle' }
  get signedIn() { return this.d.signedIn() }
  get mine(): MyCode | null { return this.signedIn ? cachedMyCode(this.d.myUserId()) : null }
  mineFailed = false
  resetting = false
  resetFailed = false
  private pending: string | null = null

  private d: AddPeopleDeps

  constructor(d: AddPeopleDeps) {
    super()
    this.d = d
  }

  /** Shows the cached code at once and refreshes it behind; a failed refresh keeps a code already on screen. */
  async loadMine() {
    if (!this.signedIn) return
    const who = this.d.myUserId()
    try {
      const fresh = await this.d.myCode()
      // The account may have changed while this was in flight: its code is not for the new one.
      if (this.d.myUserId() === who) {
        cacheMyCode(who, fresh)
        this.mineFailed = false
      }
    } catch {
      this.mineFailed = !this.mine
    }
    this.changed()
  }

  /** The old code and link stop working; people already added stay. A second press while one runs does nothing. */
  async reset() {
    if (this.resetting || !this.signedIn) return
    const who = this.d.myUserId()
    this.resetting = true
    this.changed()
    try {
      const fresh = await this.d.resetMyCode()
      if (this.d.myUserId() === who) cacheMyCode(who, fresh)
      this.resetFailed = false
    } catch {
      this.resetFailed = true
    }
    this.resetting = false
    this.changed()
  }

  /** A pasted text: a link of ours shows the confirm card; anything else is one neutral line. Nothing is sent without the yes. */
  async paste(text: string) {
    if (this.phase.kind === 'working') return
    const read = readContactLink(text)
    if (read.kind === 'notLink') return this.say(NOT_LINK_LINE)
    if (read.kind === 'badCode') return this.say(NOT_FOUND_LINE)
    await this.open(read.code)
  }

  /** The link waited for sign-in; the sheet calls this once the account is signed in. */
  async resume() {
    if (this.phase.kind !== 'waiting') return
    const { code } = this.phase
    this.phase = { kind: 'idle' }
    await this.open(code)
  }

  private async open(code: string) {
    if (this.phase.kind === 'working') return
    if (this.phase.kind === 'confirm' && this.pending === code) return
    if (!isCode(code)) return this.say(NOT_FOUND_LINE)
    if (!this.d.signedIn()) {
      this.phase = { kind: 'waiting', code }
      return this.changed()
    }
    await this.loadMine()
    if (code === this.mine?.code) return this.say(OWN_CODE_LINE)
    this.phase = { kind: 'working' }
    this.changed()
    try {
      const owner = await this.d.lookupCode(code)
      if (owner.userId === this.d.myUserId()) return this.say(OWN_CODE_LINE)
      this.pending = code
      this.phase = { kind: 'confirm', person: { userId: owner.userId, name: owner.name ?? null } }
    } catch (e) {
      this.phase = { kind: 'line', text: failure(e) }
    }
    this.changed()
  }

  /** "Add <name>". A second press while it runs does nothing. */
  async confirm() {
    if (this.phase.kind !== 'confirm' || !this.pending) return
    const { person } = this.phase
    const code = this.pending
    this.pending = null
    this.phase = { kind: 'working' }
    this.changed()
    try {
      // A pair that was already live comes back as the same contact, and the other side hears nothing a second time.
      const wasLive = (await this.d.contacts().catch(() => [] as Contact[])).some((c) => c.live && c.other.userId === person.userId)
      const contact = await this.d.addContact(code, 'link')
      this.phase = { kind: 'added', person, contactId: contact.contactId }
      this.changed()
      if (!wasLive) await this.d.announce?.(contact, 'link').catch(() => {})
    } catch (e) {
      this.phase = { kind: 'line', text: failure(e) }
    }
    this.changed()
  }

  /** Cancel on the confirm card, or Done on the added card: back to the sheet. */
  dismiss() {
    this.pending = null
    if (this.phase.kind !== 'working') this.phase = { kind: 'idle' }
    this.changed()
  }

  private say(text: string) {
    this.phase = { kind: 'line', text }
    this.changed()
  }
}
