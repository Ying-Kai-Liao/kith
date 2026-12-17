import { agentList } from '../web/shared-with-you.ts'

// A member's own "Leave <name>'s agents", the Mac side of iOS KithUI/Store/MemberLeave.swift: one leave call
// (`POST v1/computers/{id}/leave`, the caller's own membership) per computer of that sharer where this account is a
// member. The cloud is the authority, so a Mac that sleeps is no failure; it forgets the person on its next pull.
// Keep the words and the rules the same as the iPhone's.

/** The sharer's computers where this account is a member, with what the page knows of each. */
export interface LeaveTarget {
  computerId: string
  name: string
  /** Null on a cloud that does not send it yet: never left, counted as refused. */
  membershipId: string | null
  /** The Mac's last Hello said it forgets a member who left. */
  reported: boolean
}

/** What the page's alert says: a title, a detail, and whether its button tries again. */
export interface LeaveFailure {
  title: string
  detail: string
  /** False when only Macs that need an update are left: trying again changes nothing. */
  canRetry: boolean
}

export type LeaveOutcome = { kind: 'left' } | { kind: 'failed'; failure: LeaveFailure }

/** What Leave needs from the app; faked in tests. */
export interface LeaveDeps {
  leave(computerId: string, membershipId: string): Promise<void>
  /** The computer is gone from this Mac window (its chats, tokens and cache). */
  forget(computerId: string): Promise<void> | void
  refresh(): Promise<void> | void
  /** A call that failed for lack of a connection, not because the cloud refused. */
  isOffline(error: unknown): boolean
}

/**
 * Whether the button shows: only when at least one of the sharer's computers reported it, last time it was heard from
 * (never heard from: hidden, so an old Mac never offers a Leave that would strand its lends).
 */
export const canLeave = (targets: readonly LeaveTarget[]): boolean => targets.some((t) => t.reported)

export async function leaveAll(targets: readonly LeaveTarget[], owner: string, deps: LeaveDeps): Promise<LeaveOutcome> {
  const left: string[] = []
  const failed: string[] = []
  // Never called: an old Mac or cloud, which is not the same as a call that did not answer.
  const skipped: string[] = []
  let offline = true
  for (const target of targets) {
    // An old computer (no reported leave) or an old cloud (no membership id) is not left: a wrong call would end
    // nothing, or the wrong membership.
    if (!target.reported || !target.membershipId) {
      skipped.push(target.name)
      continue
    }
    try {
      await deps.leave(target.computerId, target.membershipId)
      await deps.forget(target.computerId)
      left.push(target.name)
    } catch (error) {
      failed.push(target.name)
      if (!deps.isOffline(error)) offline = false
    }
  }
  if (left.length > 0) await deps.refresh()
  if (failed.length === 0 && skipped.length === 0) return { kind: 'left' }
  if (left.length === 0) {
    return { kind: 'failed', failure: offline && failed.length > 0 && skipped.length === 0 ? leaveWords.noConnection(owner) : leaveWords.refused(owner) }
  }
  return { kind: 'failed', failure: leaveWords.partial(left, failed, skipped) }
}

/** "Kai's", "Wes'": the iPhone's InviteeCrew.possessive. */
export const possessive = (owner: string): string => (owner.endsWith('s') ? `${owner}'` : `${owner}'s`)

/** The page's words for Leave (designer, 2026-12-12), the same as MemberLeaveWords on the iPhone. */
export const leaveWords = {
  row: (owner: string) => `Leave ${possessive(owner)} agents`,
  leaving: 'Leaving…',
  title: (owner: string) => `Leave ${possessive(owner)} agents?`,
  /** `services` are the sign-ins this person connected on the sharer's computer, by name. */
  message(owner: string, services: readonly string[]): string {
    const name = possessive(owner)
    const first = services.length === 0
      ? `${name} agents and rooms stop working for you on all your devices.`
      : `${name} agents and rooms stop working for you on all your devices, and your ${agentList(services)} sign-in is deleted.`
    return `${first} ${owner} sees that you left, and has to share again for you to come back.`
  },
  noConnection: (owner: string): LeaveFailure => ({ title: `Couldn't leave ${possessive(owner)} agents`, detail: 'No connection. Nothing changed.', canRetry: true }),
  refused: (owner: string): LeaveFailure => ({ title: `Couldn't leave ${possessive(owner)} agents`, detail: 'Nothing changed.', canRetry: true }),
  /** Some computers were left. A call that failed says it didn't answer, with Try again; Macs never called (they need an update) say so and offer no button. */
  partial(left: readonly string[], failed: readonly string[], skipped: readonly string[] = []): LeaveFailure {
    const title = `Left on ${agentList(left)}`
    if (failed.length > 0) return { title, detail: `${agentList(failed)} didn't answer.`, canRetry: true }
    const tail = skipped.length === 1 ? 'needs a Kith update before you can leave it.' : 'need a Kith update first.'
    return { title, detail: `${agentList(skipped)} ${tail}`, canRetry: false }
  },
  toast: (owner: string) => `You left ${possessive(owner)} agents. Your chat with ${owner} stays.`,
}
