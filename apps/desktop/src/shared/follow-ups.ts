// The Follow-ups section of an agent's details (Routines › Follow-ups, designer spec 2026-12-08): which rows show, in
// what order, and the words on each. Pure, so the view stays thin. The iOS twin is KithFollowUp.swift / FollowUpsSection.swift.
// No pronouns for people anywhere in these words.

import type { KithFollowUp } from './kith-info.ts'

export interface FollowUpGroups {
  /** Coming and held, by fire time. */
  coming: KithFollowUp[]
  /** Ended today, latest first. */
  earlier: KithFollowUp[]
}

export const FOLLOW_UPS_FOOTER = 'Ones you ask for go off on time. The rest wait out quiet hours, 22–7.'

/** `coming` from job rows' `followUp`, `ended` from `followUpsEnded`; `botId` keeps one agent's. A row with no bot id of its
 *  own (an agent's own `kithInfo`) always passes. */
export function groupFollowUps(
  jobs: { botId?: string | null; followUp: KithFollowUp | null }[],
  ended: KithFollowUp[],
  botId: string | null = null,
): FollowUpGroups {
  const mine = (id: string | null | undefined) => botId === null || !id || id === botId
  const coming = jobs
    .filter((j) => mine(j.botId) && j.followUp?.state === 'coming')
    .map((j) => ({ ...j.followUp!, botId: j.followUp!.botId ?? j.botId ?? null }))
    .sort((a, b) => (a.at ?? Infinity) - (b.at ?? Infinity))
  const earlier = ended
    .filter((f) => f.state !== 'coming' && mine(f.botId))
    .sort((a, b) => (b.endedAt ?? b.at ?? 0) - (a.endedAt ?? a.at ?? 0))
  return { coming, earlier }
}

/** The jobs a plain routines list shows: a follow-up lives under Follow-ups and not again there. */
export const withoutFollowUps = <T extends { followUp?: KithFollowUp | null }>(jobs: T[]): T[] => jobs.filter((j) => !j.followUp)

const DAYS = ['SUN', 'MON', 'TUE', 'WED', 'THU', 'FRI', 'SAT']
const MONTHS = ['JAN', 'FEB', 'MAR', 'APR', 'MAY', 'JUN', 'JUL', 'AUG', 'SEP', 'OCT', 'NOV', 'DEC']

const startOfDay = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime()

/** "15:00", "3:45": 24 hour clock, hour unpadded. */
export function clock(ms: number): string {
  const d = new Date(ms)
  return `${d.getHours()}:${String(d.getMinutes()).padStart(2, '0')}`
}

/** The time tile: the day over the time. TODAY, TOMORROW's weekday, then the weekday within a week, else "12 DEC". */
export function tileLabel(at: number | null, now = Date.now()): { day: string; time: string } {
  if (at === null) return { day: '', time: '' }
  const days = Math.round((startOfDay(new Date(at)) - startOfDay(new Date(now))) / 86_400_000)
  const d = new Date(at)
  const day = days === 0 ? 'TODAY' : days > 0 && days < 7 ? DAYS[d.getDay()] : `${d.getDate()} ${MONTHS[d.getMonth()]}`
  return { day, time: clock(at) }
}

/** Held for quiet hours: it fires at `notify.until`, and the tile shows that new time, outlined. */
export const isHeld = (f: KithFollowUp) => f.state === 'coming' && f.notify?.kind === 'held'

/** When a coming row's tile shows: the held time when held, else the set time. */
export const shownAt = (f: KithFollowUp) => (isHeld(f) ? (f.notify!.until ?? f.at) : f.at)

/** Who cancelled, from the host's plain sentence ("cancelled by Kai", "cancelled by personal: trip moved"). The agent's own
 *  name means the agent did; anything else is the person. */
function cancelledLine(f: KithFollowUp): string {
  const why = f.endedWhy ?? ''
  const m = /^cancelled by ([^:·]+?)\s*(?:[:·]\s*(.+))?$/i.exec(why.trim())
  const time = f.endedAt !== null ? ` ${clock(f.endedAt)}` : ''
  if (m && f.agent && m[1].toLowerCase() === f.agent.toLowerCase()) return m[2] ? `Cancelled by ${f.agent} · ${m[2]}` : `Cancelled by ${f.agent}`
  if (!m && why) return `Cancelled · ${why}`
  return `Cancelled by you${time}`
}

/** The line under the title; "" when there is nothing to say (a coming row with no quote). */
export function stateLine(f: KithFollowUp): string {
  switch (f.state) {
    case 'coming': {
      if (isHeld(f)) {
        const until = shownAt(f)
        return until !== null ? `Quiet hours · set for ${clock(until)}` : 'Quiet hours'
      }
      if (!f.quote) return f.ownerRequested ? 'You asked' : ''
      return f.ownerRequested ? `You: “${f.quote}”` : `“${f.quote}”`
    }
    case 'fired': {
      if (f.notify?.kind === 'silent') {
        return f.notify.countToday !== null ? `Posted without sound · ${f.notify.countToday} today already` : 'Posted without sound'
      }
      const at = f.endedAt !== null ? `Posted ${clock(f.endedAt)}` : 'Posted'
      return f.endedWhy && f.endedWhy.toLowerCase() !== 'posted' ? `${at} · ${f.endedWhy}` : at
    }
    case 'expired':
      return f.endedWhy ? `Not needed · ${f.endedWhy}` : 'Not needed'
    case 'cancelled':
      return cancelledLine(f)
  }
}

/** Timers as the pending cancels use them; a test passes its own. */
export interface Scheduler {
  set(fn: () => void, ms: number): unknown
  clear(handle: unknown): void
}
const realScheduler: Scheduler = { set: (fn, ms) => setTimeout(fn, ms), clear: (h) => clearTimeout(h as ReturnType<typeof setTimeout>) }

export const UNDO_MS = 5000

/** Cancels waiting out their Undo: nothing is sent until the time is up. A second Cancel on the same follow-up while it
 *  waits (or after it was sent) starts nothing; Undo then Cancel again starts a fresh wait. */
export class PendingCancels {
  private timers = new Map<string, unknown>()
  private sent = new Set<string>()

  private readonly send: (f: KithFollowUp) => void | Promise<void>
  private readonly changed: () => void
  private readonly sched: Scheduler

  constructor(send: (f: KithFollowUp) => void | Promise<void>, changed: () => void = () => {}, sched: Scheduler = realScheduler) {
    this.send = send
    this.changed = changed
    this.sched = sched
  }

  has(id: string): boolean { return this.timers.has(id) }

  start(f: KithFollowUp): void {
    if (this.timers.has(f.id) || this.sent.has(f.id)) return
    this.timers.set(f.id, this.sched.set(() => this.fire(f), UNDO_MS))
    this.changed()
  }

  undo(id: string): void {
    const timer = this.timers.get(id)
    if (timer === undefined) return
    this.sched.clear(timer)
    this.timers.delete(id)
    this.changed()
  }

  /** Leaving the page commits what was cancelled. */
  flush(rows: KithFollowUp[]): void {
    for (const f of rows) if (this.timers.has(f.id)) {
      this.sched.clear(this.timers.get(f.id))
      this.fire(f)
    }
  }

  /** The host's answer failed: the row may be cancelled again. */
  failed(id: string): void { this.sent.delete(id) }

  private fire(f: KithFollowUp): void {
    this.timers.delete(f.id)
    this.sent.add(f.id)
    this.changed()
    void Promise.resolve(this.send(f))
  }
}
