import { cardStopped, cardUsable, type ShareCard } from '../../shared/people-share.ts'
import { Observable } from '../lib/observable.ts'

/** What opening a share card needs from the app around it; the window supplies the real ones, tests supply fakes. */
export interface OpenDeps {
  /** This device already belongs to the card's computer: no invite is needed. */
  isMember(computerId: string): boolean
  /** The chat with the shared agent on that computer (falls back to the chat list when it isn't there yet). */
  startChat(computerId: string, agent: string): Promise<boolean>
  /** The existing invite join with the card's computer, invite and token. The words of a failure are the join's own. */
  join(link: { computerId: string; inviteId: string; token: string }): Promise<{ ok: true } | { ok: false; text: string }>
  /** One sealed event about the card into the chat it is in (the sender fills in `ofUser`). True when the cloud has it. */
  send(event: 'shareOpened' | 'shareReopen', card: string, text: string): Promise<boolean>
  now(): number
}

export type OpenState =
  | { kind: 'idle' }
  | { kind: 'opening' }
  /** shareReopen is sent; the owner's Mac answers with a fresh card. */
  | { kind: 'asking' }
  | { kind: 'failed'; text: string }

/** The receiver's Open on a card: join if needed, start the chat, tell the owner's card once. One per card; a second press does nothing while it runs. */
export class ShareOpener extends Observable {
  private states = new Map<string, OpenState>()
  /** Cards whose shareOpened is sent (or already known to be): it goes once. */
  private told = new Set<string>()
  private d: OpenDeps

  constructor(d: OpenDeps) {
    super()
    this.d = d
  }

  state(card: string): OpenState {
    return this.states.get(card) ?? { kind: 'idle' }
  }

  private set(card: string, s: OpenState) {
    this.states.set(card, s)
    this.changed()
  }

  async open(c: ShareCard, ownerName: string): Promise<void> {
    const was = this.state(c.card).kind
    // While asking, a second press waits for the fresh card; once it brings a usable invite, Open goes on.
    if (was === 'opening' || cardStopped(c) || (was === 'asking' && !this.d.isMember(c.computerId) && !cardUsable(c, this.d.now()))) return
    const agent = c.agents.find((a) => !a.stopped)?.agent
    if (!agent) return
    this.set(c.card, { kind: 'opening' })
    try {
      if (!this.d.isMember(c.computerId)) {
        if (!cardUsable(c, this.d.now())) {
          // No token (a new phone or browser) or an expired invite: ask the owner's Mac to send the card again.
          const sent = await this.d.send('shareReopen', c.card, `Asking ${ownerName} to send this again`)
          return this.set(c.card, sent ? { kind: 'asking' } : { kind: 'failed', text: "Couldn't ask. Check your connection and try again." })
        }
        const joined = await this.d.join({ computerId: c.computerId, inviteId: c.inviteId!, token: c.token! })
        if (!joined.ok) return this.set(c.card, { kind: 'failed', text: joined.text })
      }
      // Only a chat that really opened counts as opened: a failed start says so and tells the owner nothing.
      if (!(await this.d.startChat(c.computerId, agent))) return this.set(c.card, { kind: 'failed', text: "Couldn't open this yet. Try again in a moment." })
      this.set(c.card, { kind: 'idle' })
      if (c.openedAt === null && !this.told.has(c.card)) {
        this.told.add(c.card)
        // Best effort: the chat is open either way; a lost one is said again by the next Open.
        if (!(await this.d.send('shareOpened', c.card, 'Opened'))) this.told.delete(c.card)
      }
    } catch (e) {
      this.set(c.card, { kind: 'failed', text: e instanceof Error && e.message ? e.message : "Couldn't open this. Try again." })
    }
  }
}
