/**
 * What the chat shows of an agent's follow-ups: a chip under the message that made the promise, and a line
 * on the fired reply (serve/docs/bot-info.md, "Follow-ups"). Pure, so the states are testable.
 */

/** The part of a follow-up the chat reads (the shared `KithFollowUp` satisfies it). */
export interface ChipFollowUp {
  id: string
  jobId: string
  state: 'coming' | 'fired' | 'expired' | 'cancelled'
  reason: string
  /** When it is due, epoch ms. */
  at: number | null
  quote: string | null
  source: { chat: string; thread: string | null; entry: string | null } | null
  endedAt?: number | null
  reply?: { chat: string; entry: string } | null
}

const pad = (n: number) => String(n).padStart(2, '0')
const clock = (ms: number) => { const d = new Date(ms); return `${pad(d.getHours())}:${pad(d.getMinutes())}` }
const sameDay = (a: number, b: number) => new Date(a).toDateString() === new Date(b).toDateString()

/** The chip's words: "today 15:00" while coming, then "done 15:00", "not needed" or "cancelled". */
export function chipText(f: ChipFollowUp, now: number = Date.now()): string {
  switch (f.state) {
    case 'fired': return `done ${clock(f.endedAt ?? f.at ?? now)}`
    case 'expired': return 'not needed'
    case 'cancelled': return 'cancelled'
    case 'coming': {
      if (f.at === null) return 'coming'
      if (sameDay(f.at, now)) return `today ${clock(f.at)}`
      if (sameDay(f.at, now + 86_400_000)) return `tomorrow ${clock(f.at)}`
      const d = new Date(f.at)
      return `${d.toLocaleDateString('en-GB', { day: 'numeric', month: 'short' })} ${clock(f.at)}`
    }
  }
}

/** Follow-ups by the entry whose promise they are tied to; one without a source entry has no chip. */
export function chipsByEntry(followUps: ChipFollowUp[]): Map<string, ChipFollowUp[]> {
  const out = new Map<string, ChipFollowUp[]>()
  for (const f of followUps) {
    const id = f.source?.entry
    if (!id) continue
    out.set(id, [...(out.get(id) ?? []), f])
  }
  for (const list of out.values()) list.sort((a, b) => (a.at ?? 0) - (b.at ?? 0))
  return out
}

/** The follow-up a fired reply entry answers: by the entry's own mark when it has one, else by the listing's `reply.entry`. */
export function followUpOfReply(followUps: ChipFollowUp[], entryId: string, mark: { id?: unknown } | null | undefined): ChipFollowUp | null {
  const id = mark && typeof mark.id === 'string' ? mark.id : null
  return (id ? followUps.find((f) => f.id === id) : undefined) ?? followUps.find((f) => f.reply?.entry === entryId) ?? null
}

/** The promise the reply line quotes: the owner's words, else the reason the agent gave. */
export function replyLineText(f: ChipFollowUp, markQuote?: string | null): string {
  return (markQuote || f.quote || f.reason).trim()
}

/** What a chip does when tapped: the menu while coming, a jump to the reply once done, nothing otherwise. */
export function chipTap(f: ChipFollowUp): 'menu' | 'reply' | null {
  if (f.state === 'coming') return 'menu'
  return f.state === 'fired' && f.reply?.entry ? 'reply' : null
}
