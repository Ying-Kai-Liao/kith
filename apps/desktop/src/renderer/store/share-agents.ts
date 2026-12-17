import type { Contact } from '../../shared/cloud-contract.gen.ts'
import type { ShareAgentParams, ShareAgentResult, ShareLevel } from '../../shared/host-contract.gen.ts'
import { randomRequestId, removedRefusal } from '../../shared/people-share.ts'
import { Observable } from '../lib/observable.ts'

/** What a share asks of the owner's host and of the cloud; the real ones are in share-deps.ts, fakes in tests and the demo. */
export interface ShareDeps {
  shareAgent(params: ShareAgentParams): Promise<ShareAgentResult>
  /** Lifts the owner's removal of a contact that is live again. */
  unrevokePerson(userId: string): Promise<unknown>
  contacts(): Promise<Contact[]>
  /** Undo of an end the owner made. */
  undoEnd(contactId: string, epoch: number): Promise<unknown>
  /** The owner's switch for the guest's own accounts; absent on a host or screen that has no such switch. */
  setGuestAccounts?(agent: string, person: string, on: boolean): Promise<unknown>
  newRequestId?: () => string
}

export type SharePhase =
  | { kind: 'idle' }
  | { kind: 'sending' }
  /** Done. `sent` is false while the card waits for the cloud; a retry with the same request sends it once. */
  | { kind: 'shared'; result: ShareAgentResult; /** The share went through but the accounts switch didn't; it can be set again from the person's page. */ accountsFailed?: boolean }
  /** The owner removed this person. Not an error: the way back is "Add <name> back", then the same share goes again. */
  | { kind: 'removed'; canAddBack: boolean; working: boolean }
  /** A plain line for anything else (the host's own words when it has them). */
  | { kind: 'failed'; text: string }

const messageOf = (e: unknown) => {
  const m = (e as { message?: unknown } | null)?.message
  return typeof m === 'string' && m ? m : "Couldn't share. Check your connection and try again."
}

/** One "Share with <name>": the agents ticked, the level, and the request id that makes a retry the same share. */
export class ShareModel extends Observable {
  phase: SharePhase = { kind: 'idle' }
  agents: string[]
  level: ShareLevel = 'ask'
  /** "Can use <name>'s accounts": off by default, applied to each shared agent once the share has gone through. */
  ownAccounts = false
  /** One id per share, kept for a retry (a double press, a failure, an add back) and renewed when what is shared changes. */
  private requestId: string
  private attempted = false

  private d: ShareDeps
  readonly userId: string

  constructor(d: ShareDeps, userId: string, agents: string[] = []) {
    super()
    this.d = d
    this.userId = userId
    this.agents = [...agents]
    this.requestId = this.newId()
  }

  private newId = () => (this.d.newRequestId ?? randomRequestId)()

  get id() {
    return this.requestId
  }

  get busy() {
    return this.phase.kind === 'sending' || (this.phase.kind === 'removed' && this.phase.working)
  }

  private edited() {
    // What was sent under this id was something else: the next press is a new share.
    if (this.attempted) {
      this.requestId = this.newId()
      this.attempted = false
    }
    if (this.phase.kind === 'shared' || this.phase.kind === 'failed') this.phase = { kind: 'idle' }
    this.changed()
  }

  toggle(agent: string) {
    this.agents = this.agents.includes(agent) ? this.agents.filter((a) => a !== agent) : [...this.agents, agent]
    this.edited()
  }

  get canOwnAccounts() {
    return !!this.d.setGuestAccounts
  }

  setOwnAccounts(on: boolean) {
    if (on === this.ownAccounts) return
    this.ownAccounts = on
    this.edited()
  }

  setLevel(level: ShareLevel) {
    if (level === this.level) return
    this.level = level
    this.edited()
  }

  /** Share with the ticked agents. A press while one is running does nothing, so a double click is one share. */
  async share(): Promise<void> {
    if (this.busy || this.agents.length === 0) return
    this.attempted = true
    this.phase = { kind: 'sending' }
    this.changed()
    try {
      const result = await this.d.shareAgent({ userId: this.userId, agents: this.agents.map((agent) => ({ agent, level: this.level })), requestId: this.requestId })
      this.phase = (await this.applyAccounts(result.personId)) ? { kind: 'shared', result, accountsFailed: true } : { kind: 'shared', result }
    } catch (e) {
      this.phase = removedRefusal(e) ? { kind: 'removed', canAddBack: true, working: false } : { kind: 'failed', text: messageOf(e) }
    }
    this.changed()
  }

  /** The switch goes on after the share, for the person the host named. True when it didn't take. */
  private async applyAccounts(person: string): Promise<boolean> {
    const set = this.d.setGuestAccounts
    if (!this.ownAccounts || !set) return false
    try {
      for (const agent of this.agents) await set.call(this.d, agent, person, true)
      return false
    } catch {
      return true
    }
  }

  /**
   * "Add <name> back" after the host's refusal: an ended contact the owner may undo is undone in the cloud, a live one is
   * lifted on the host, then the same share goes again under the same request id. A second refusal ends here with the
   * button still there; nothing loops.
   */
  async addBack(): Promise<void> {
    if (this.phase.kind !== 'removed' || this.phase.working) return
    this.phase = { kind: 'removed', canAddBack: true, working: true }
    this.changed()
    try {
      const mine = (await this.d.contacts()).find((c) => c.other.userId === this.userId)
      if (!mine) throw new Error("Couldn't find this person in your contacts.")
      if (!mine.live) {
        if (!mine.mayUndo) {
          this.phase = { kind: 'removed', canAddBack: false, working: false }
          return this.changed()
        }
        await this.d.undoEnd(mine.contactId, mine.epoch)
      } else {
        await this.d.unrevokePerson(this.userId)
      }
    } catch (e) {
      this.phase = { kind: 'failed', text: messageOf(e) }
      return this.changed()
    }
    this.phase = { kind: 'idle' }
    await this.share()
  }
}
