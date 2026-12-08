import type { GuestAccounts, GuestAccountsSet, GuestShare } from '../../shared/host-contract.gen.ts'
import { Observable } from '../lib/observable.ts'

/** What the owner's switches ask of the host (`guestAccounts`, `setGuestAccounts`); fakes in tests and the gallery. */
export interface GuestAccountsDeps {
  guestAccounts(agent?: string): Promise<GuestAccounts>
  setGuestAccounts(agent: string, person: string, on: boolean): Promise<GuestAccountsSet>
}

const messageOf = (e: unknown) => {
  const m = (e as { message?: unknown } | null)?.message
  return typeof m === 'string' && m ? m : "Couldn't change that. Try again."
}

/** The owner's per-share switch for a guest's own accounts, and the services the guest chose. Never holds an email: the host sends none. */
export class GuestAccountsModel extends Observable {
  shares: GuestShare[] = []
  /** False once a host says it has no such method: the switch then doesn't show. */
  supported: boolean | null = null
  error: string | null = null
  busy = false

  private d: GuestAccountsDeps

  constructor(d: GuestAccountsDeps) {
    super()
    this.d = d
  }

  async load(agent?: string): Promise<void> {
    try {
      const got = await this.d.guestAccounts(agent)
      // A load for one agent keeps the shares of the others.
      this.shares = agent ? [...this.shares.filter((s) => s.agent !== agent), ...got.shares] : got.shares
      this.supported = true
    } catch (e) {
      this.supported = this.supported === true ? true : false
      if (this.supported) this.error = messageOf(e)
    }
    this.changed()
  }

  get(agent: string, person: string): GuestShare | null {
    return this.shares.find((s) => s.agent === agent && s.person === person) ?? null
  }

  on(agent: string, person: string): boolean {
    return this.get(agent, person)?.ownAccounts === true
  }

  /** Turning it off needs a question only while the guest has an account in use for this agent. */
  needsConfirmToTurnOff(agent: string, person: string): boolean {
    const s = this.get(agent, person)
    return !!s && s.ownAccounts && s.services.length > 0
  }

  async set(agent: string, person: string, on: boolean): Promise<boolean> {
    if (this.busy) return false
    this.busy = true
    this.error = null
    this.changed()
    try {
      await this.d.setGuestAccounts(agent, person, on)
      await this.load(agent)
      return true
    } catch (e) {
      this.error = messageOf(e)
      return false
    } finally {
      this.busy = false
      this.changed()
    }
  }
}
