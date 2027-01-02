import type { HostDisk, HostHealth } from '@shared/host-contract.gen'

/** What the Computers settings and the roster say about how a Mac is doing (the host's hostHealth); the host judges, this only words it. */
export type MachineState = 'ok' | 'busy' | 'lowDisk' | 'unknown'

export interface Problem {
  kind: 'held' | 'memory' | 'space'
  title: string
  detail: string
  /** space only: the lowest free bytes on a Kith disk, the baseline a dismissal is measured against. */
  freeBytes?: number
}

/** A problem the person dismissed on one computer, keyed by its stable id. freeBytes is the space left when dismissed (space only). */
export interface Dismissal {
  computer: string
  kind: Problem['kind']
  freeBytes?: number
}

const GB = 1e9
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null)
const agents = (n: number) => (n === 1 ? '1 agent is' : `${n} agents are`)

/** An older host sends no state, and a word this version doesn't know reads the same: nothing is said. */
export function stateOf(h: HostHealth | null | undefined): MachineState {
  const s = h?.state
  return s === 'ok' || s === 'busy' || s === 'lowDisk' ? s : 'unknown'
}

/** { percent, cores, load1 } from the host's json, or null where unread. */
export function cpuOf(h: HostHealth) {
  const c = h.cpu as Record<string, unknown> | null | undefined
  const percent = num(c?.percent)
  if (percent === null) return null
  return { percent, cores: num(c?.cores), load1: num(c?.load1) }
}

/** Decimal GB like Finder: no decimals from 10 GB, one below; TB from 1,000 GB. */
export function formatBytes(bytes: number): string {
  const unit = bytes >= 1000 * GB ? 'TB' : 'GB'
  const v = bytes / (unit === 'TB' ? 1000 * GB : GB)
  return `${v >= 10 ? Math.round(v) : Math.round(v * 10) / 10} ${unit}`
}

export const percent = (p: number) => `${Math.round(p)}%`

/** The Data volume is the Mac's disk to the person. */
export const diskName = (d: HostDisk) => (d.mount === '/System/Volumes/Data' || d.name === 'Data' ? 'Macintosh HD' : d.name)

export const kithDisks = (h: HostHealth): HostDisk[] => (h.disks ?? []).filter((d) => (d.kith ?? []).length > 0)

const lowestFree = (h: HostHealth) => kithDisks(h).reduce<HostDisk | null>((m, d) => (!m || d.freeBytes < m.freeBytes ? d : m), null)

/** The words after the name on a row; null says nothing. warning is amber, otherwise secondary grey. */
export function rowStatus(h: HostHealth | null | undefined): { text: string; warning: boolean } | null {
  const state = stateOf(h)
  if (!h || state === 'unknown' || state === 'ok') return null
  if (state === 'lowDisk') return { text: 'Low on space', warning: true }
  if (h.holding) return { text: `Busy · ${h.gate?.waiting ?? 0} waiting`, warning: true }
  return { text: 'Busy', warning: false }
}

/** Held runs, then low space: the roster card shows the first, the sheet all. Busy alone is none. Callers pass health only for a Mac that can be reached. */
export function problems(name: string, h: HostHealth | null | undefined): Problem[] {
  if (!h || stateOf(h) === 'unknown') return []
  const out: Problem[] = []
  const waiting = agents(h.gate?.waiting ?? 0)
  if (h.holding && h.gate?.blocked === 'memory') {
    out.push({ kind: 'memory', title: `${name} is short on memory`, detail: `${waiting} waiting until memory frees up.` })
  } else if (h.holding && h.gate?.blocked === 'slots' && stateOf(h) === 'busy') {
    const n = h.claudeProcesses
    const running = typeof n === 'number' ? `${n} Claude ${n === 1 ? 'process is' : 'processes are'} running` : 'Too many Claude processes are running'
    out.push({ kind: 'held', title: `${name} is overloaded`, detail: `${running}, so ${waiting} waiting to start.` })
  }
  const disk = lowestFree(h)
  if (stateOf(h) === 'lowDisk' && disk) {
    const where = (disk.kith ?? []).includes('agents') ? 'where your agents keep their work' : 'where Kith runs'
    out.push({ kind: 'space', title: `${name} is almost out of space`, detail: `${formatBytes(disk.freeBytes)} left on ${diskName(disk)}, ${where}.`, freeBytes: disk.freeBytes })
  }
  return out
}

/**
 * The problems to show on a computer's roster card, given what the person dismissed there. A dismissed problem stays
 * hidden until it is news again: it was seen to clear (the Mac answered and no longer has it), or, for low space, free
 * space fell below half of what it was at dismissal. An offline Mac, a failed call or an unknown state clears nothing,
 * so callers pass `h` only for a Mac that answered just now. Returns this computer's stale dismissals dropped; the same
 * array when nothing changed, so the caller writes only then.
 */
export function shownProblems(computer: string, all: Problem[], dismissals: Dismissal[], h: HostHealth | null | undefined): { shown: Problem[]; dismissals: Dismissal[] } {
  const mine = dismissals.filter((d) => d.computer === computer)
  const answered = !!h && stateOf(h) !== 'unknown'
  const stale = new Set<Dismissal>()
  const shown = all.filter((p) => {
    const d = mine.find((x) => x.kind === p.kind)
    if (!d) return true
    if (p.kind === 'space' && d.freeBytes !== undefined && p.freeBytes !== undefined && p.freeBytes < d.freeBytes / 2) {
      stale.add(d)
      return true
    }
    return false
  })
  if (answered) for (const d of mine) if (!all.some((p) => p.kind === d.kind)) stale.add(d)
  return { shown, dismissals: stale.size ? dismissals.filter((d) => !stale.has(d)) : dismissals }
}

export const agentsLine = (h: HostHealth) =>
  h.gate ? `${h.gate.running} running of ${h.gate.maxRunning}${h.gate.waiting > 0 ? ` · ${h.gate.waiting} waiting` : ''}` : null

export function memoryOf(h: HostHealth) {
  const m = h.memory
  const used = num(m?.usedBytes)
  const total = num(m?.totalBytes)
  const pressure = m?.pressure
  if (used === null || total === null || !pressure) return null
  const word = pressure === 'normal' ? 'Normal' : pressure === 'warn' ? 'Tight' : 'Critical'
  const swap = num(m.swapUsedBytes)
  // "12 of 16 GB used": the unit is said once when both sides share it.
  const [u, t] = [formatBytes(used), formatBytes(total)]
  const line = `${u.split(' ')[1] === t.split(' ')[1] ? u.split(' ')[0] : u} of ${t} used${pressure !== 'normal' && swap ? ` · ${formatBytes(swap)} swap` : ''}`
  return { word, line, ratio: Math.min(1, used / total), strained: pressure !== 'normal' }
}

/** One kith-tagged disk's row: the amber meter is for the disk the host called low (the lowest-free one while lowDisk). */
export function diskOf(h: HostHealth, d: HostDisk) {
  const tags = d.kith ?? []
  const note = tags.includes('machine') && tags.includes('agents') ? "Kith and your agents' work live here" : tags.includes('agents') ? "your agents' work" : 'Kith runs here'
  return {
    name: diskName(d),
    line: `${formatBytes(d.freeBytes)} free of ${formatBytes(d.totalBytes)} · ${note}`,
    ratio: d.totalBytes > 0 ? Math.min(1, 1 - d.freeBytes / d.totalBytes) : 0,
    strained: stateOf(h) === 'lowDisk' && lowestFree(h) === d,
  }
}

/** "Updated just now" under 5 s, then "Updated 12 s ago", then minutes. */
export function updatedAgo(at: number, now: number): string {
  const s = Math.max(0, Math.round((now - at) / 1000))
  return s < 5 ? 'Updated just now' : s < 60 ? `Updated ${s} s ago` : `Updated ${Math.floor(s / 60)} min ago`
}
