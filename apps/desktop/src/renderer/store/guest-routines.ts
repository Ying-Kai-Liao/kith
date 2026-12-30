import type { GuestRoutine, GuestRoutines } from '../../shared/host-contract.gen.ts'
import { sentenceName } from '../../shared/person-name.ts'
import { isUnsupportedHost } from '../../shared/kith-info.ts'
import { Observable } from '../lib/observable.ts'
import { possessive } from './member-leave.ts'

/** What the owner's routines switch asks of the host (`guestRoutines`, `setGuestRoutines`); fakes in tests and the gallery. */
export interface GuestRoutinesDeps {
  guestRoutines(agent?: string, person?: string): Promise<GuestRoutines>
  setGuestRoutines(agent: string, person: string, on: boolean): Promise<GuestRoutine>
}

/** The call may or may not have reached the host: anything without the host's own status. */
export const noReply = (e: unknown) => !(e as { status?: number } | null)?.status

/** Under a switch that is off while routines are kept. Without a count there is no line. */
export function stoppedLine(name: string, share: GuestRoutine): string | null {
  if (share.on || !share.kept) return null
  return share.kept === 1
    ? `${possessive(sentenceName(name))} routine is stopped. It goes on when you turn this on.`
    : `${possessive(sentenceName(name))} ${share.kept} routines are stopped. They go on when you turn this on.`
}

/** What Stop sharing asks, or null to stop without asking. No count is not zero: it asks. */
export function stopBody(agentName: string, name: string, kept: number | null | undefined): string | null {
  if (kept === 0) return null
  if (kept == null) return `Any routines ${name} has with ${agentName} end for good. Sharing again doesn't bring them back.`
  return kept === 1
    ? `${possessive(sentenceName(name))} routine with ${agentName} ends for good. Sharing again doesn't bring it back.`
    : `${possessive(sentenceName(name))} ${kept} routines with ${agentName} end for good. Sharing again doesn't bring them back.`
}

/** What follows "Shared with <name>." when a switch didn't take with the share; null when both did. */
export function sharedSwitchNote(name: string, routinesFailed: boolean, accountsFailed: boolean): string | null {
  if (routinesFailed && accountsFailed) return `Couldn't turn on routines or ${possessive(name)} accounts.`
  if (routinesFailed) return `Couldn't turn on routines. Try again from ${possessive(name)} page.`
  if (accountsFailed) return `Couldn't turn on ${possessive(name)} accounts. Try again from ${possessive(name)} page.`
  return null
}

const keyOf = (agent: string, person: string) => `${agent}\n${person}`

/**
 * The owner's switch "may have routines" on a person's share. It only ever holds what the host said, so a view draws a
 * switch from `get` and never an off one before the host has answered. The host sends no event: a view loads on open.
 */
export class GuestRoutinesModel extends Observable {
  private shares: GuestRoutine[] = []
  /** Null until a read has answered; false for a host with no such method. */
  supported: boolean | null = null
  private inFlight = new Set<string>()
  private failures = new Map<string, string>()
  private stopping = new Set<string>()
  // Reads and sets are numbered, so a read that started before a set can't put the old value back.
  private seq = 0
  private newest = 0

  private d: GuestRoutinesDeps

  constructor(d: GuestRoutinesDeps) {
    super()
    this.d = d
  }

  get(agent: string, person: string): GuestRoutine | null {
    return this.shares.find((s) => s.agent === agent && s.person === person) ?? null
  }

  changing(agent: string, person: string): boolean {
    return this.inFlight.has(keyOf(agent, person))
  }

  /** The red line under this share's row. */
  failure(agent: string, person: string): string | null {
    return this.failures.get(keyOf(agent, person)) ?? null
  }

  checkingStop(agent: string, person: string): boolean {
    return this.stopping.has(keyOf(agent, person))
  }

  /** A failed read keeps what the host last said; only an unknown method drops it. */
  async load(agent: string): Promise<boolean> {
    const seq = ++this.seq
    try {
      const got = await this.d.guestRoutines(agent)
      if (seq < this.newest) return true
      this.newest = seq
      this.shares = [...this.shares.filter((s) => s.agent !== agent), ...got.shares.filter((s) => s.agent === agent)]
      this.supported = true
      this.changed()
      return true
    } catch (e) {
      if (isUnsupportedHost(e)) {
        this.supported = false
        this.shares = []
        this.changed()
      }
      return false
    }
  }

  /** Drops what was read, when another view may have changed it: no row is better than an old value. */
  forget() {
    this.shares = []
    this.supported = null
    this.newest = ++this.seq
    this.changed()
  }

  private put(row: GuestRoutine) {
    this.newest = ++this.seq
    this.shares = [...this.shares.filter((s) => s.agent !== row.agent || s.person !== row.person), row]
  }

  /** True when the host has the switch as asked. A second call while one runs sends nothing. */
  async set(agent: string, person: string, on: boolean, words: { name: string; computer: string }): Promise<boolean> {
    const key = keyOf(agent, person)
    if (this.inFlight.has(key)) return false
    this.inFlight.add(key)
    this.failures.delete(key)
    this.changed()
    const failed = on ? "Couldn't turn this on. Try again." : `Couldn't turn this off. ${possessive(words.name)} routines are still on. Try again.`
    try {
      this.put(await this.d.setGuestRoutines(agent, person, on))
      return true
    } catch (e) {
      if (!noReply(e)) {
        const reason = (e as { message?: string }).message
        this.failures.set(key, reason || failed)
      } else if (!(await this.load(agent))) {
        this.failures.set(key, `Couldn't reach ${words.computer}. This may not have changed.`)
      } else if (this.get(agent, person)?.on === on) {
        return true
      } else {
        this.failures.set(key, failed)
      }
      return false
    } finally {
      this.inFlight.delete(key)
      this.changed()
    }
  }

  /**
   * Before Stop sharing: reads again, as a routine may be newer than the page. Gives the question's body, null to stop
   * without asking (an old host, no routines, no share left), or undefined while an earlier press is still reading.
   */
  async beforeStop(agent: string, agentName: string, person: string, name: string): Promise<string | null | undefined> {
    const key = keyOf(agent, person)
    if (this.stopping.has(key)) return undefined
    this.stopping.add(key)
    this.changed()
    try {
      const got = await this.d.guestRoutines(agent, person)
      const share = got.shares.find((s) => s.agent === agent && s.person === person)
      return share ? stopBody(agentName, name, share.kept) : null
    } catch (e) {
      return isUnsupportedHost(e) ? null : stopBody(agentName, name, undefined)
    } finally {
      this.stopping.delete(key)
      this.changed()
    }
  }
}
