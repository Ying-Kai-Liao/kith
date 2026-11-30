// A routine is a Kith schedule (kith-sched through the core). The host answers `kithSchedules`, `kithScheduleSave` and
// `kithScheduleRuns`; this file parses what they say and says it in plain words. Lenient on purpose: a host a little
// newer or older than the app still draws what it can.

export type RoutineTriggerSpec =
  | { type: 'cron'; expr: string; tz: string | null }
  | { type: 'interval'; every: number | string }
  | { type: 'once'; at: number }

/** One routine of one agent. `cron` is null for a trigger-only job, which carries `trigger`. */
export interface KithRoutine {
  id: string
  botId: string
  agent: string
  name: string | null
  task: string
  cron: string | null
  trigger: RoutineTriggerSpec | null
  tz: string | null
  timeout: number | null
  paused: boolean
  lastRun: number | null
  /** running, queued, failed, cancelled, done, or null (never ran). */
  lastStatus: string | null
  nextRun: number | null
  /** An imported job's edit may be refused by the core; the host's own words say why. */
  source: string | null
}

export interface KithRoutineListing {
  routines: KithRoutine[]
  /** Bot id → why that agent's routines couldn't be read. */
  errors: Record<string, string>
  fetchedAt: number | null
}

export interface KithRoutineRun {
  id: string
  at: number | null
  status: string | null
}

export interface KithRoutineResult {
  routine: KithRoutine | null
  id: string | null
  error: string | null
  fetchedAt: number | null
}

type Raw = Record<string, unknown>
const isObject = (v: unknown): v is Raw => !!v && typeof v === 'object' && !Array.isArray(v)
const str = (v: unknown): string | null => (typeof v === 'string' && v !== '' ? v : null)
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null)

function parseTrigger(raw: unknown): RoutineTriggerSpec | null {
  if (!isObject(raw)) return null
  if (raw.type === 'cron' && str(raw.expr)) return { type: 'cron', expr: str(raw.expr)!, tz: str(raw.tz) }
  if (raw.type === 'interval' && (num(raw.every) !== null || str(raw.every))) return { type: 'interval', every: (num(raw.every) ?? str(raw.every))! }
  if (raw.type === 'once' && num(raw.at) !== null) return { type: 'once', at: num(raw.at)! }
  return null
}

/** The host's job rows are snake_case (`last_run`) for what kith-sched prints and camelCase for what the host adds. */
export function parseKithRoutine(raw: unknown, fallbackBot = ''): KithRoutine | null {
  if (!isObject(raw)) return null
  const id = str(raw.id)
  if (!id) return null
  return {
    id,
    botId: str(raw.botId) ?? fallbackBot,
    agent: str(raw.agent) ?? '',
    name: str(raw.name),
    task: str(raw.task) ?? '',
    cron: str(raw.cron),
    trigger: parseTrigger(raw.trigger),
    tz: str(raw.tz),
    timeout: num(raw.timeout),
    paused: raw.paused === true,
    lastRun: num(raw.last_run),
    lastStatus: str(raw.last_status),
    nextRun: num(raw.next_run),
    source: str(raw.source),
  }
}

export function parseKithRoutineListing(raw: unknown): KithRoutineListing {
  const r = isObject(raw) ? raw : {}
  const routines = (Array.isArray(r.schedules) ? r.schedules : []).flatMap((s) => parseKithRoutine(s) ?? [])
  const errors: Record<string, string> = {}
  if (isObject(r.errors)) for (const [k, v] of Object.entries(r.errors)) errors[k] = typeof v === 'string' ? v : String(v)
  return { routines, errors, fetchedAt: num(r.fetchedAt) }
}

/** `kithSchedule` answers the agent's read-back or an `error`; `kithScheduleSave` adds the job's `id`. */
export function parseKithRoutineResult(raw: unknown, id: string, botId: string): KithRoutineResult {
  const r = isObject(raw) ? raw : {}
  const info = isObject(r.info) ? r.info : null
  const jobs = info && Array.isArray(info.schedules) ? info.schedules : []
  const want = str(r.id) ?? id
  const routine = jobs.flatMap((j) => parseKithRoutine(j, botId) ?? []).find((j) => j.id === want) ?? null
  return { routine, id: str(r.id), error: str(r.error), fetchedAt: num(r.fetchedAt) }
}

export function parseKithRoutineRuns(raw: unknown): KithRoutineRun[] {
  const r = isObject(raw) ? raw : {}
  return (Array.isArray(r.runs) ? r.runs : []).flatMap((run, i) => {
    if (!isObject(run)) return []
    const at = num(run.at) ?? num(run.started) ?? num(run.ts) ?? num(run.last_run)
    return [{ id: str(run.id) ?? `${at ?? 'run'}-${i}`, at, status: str(run.status) ?? str(run.last_status) }]
  })
}

/** The job id said as a name: `weekly-opportunities` is "Weekly opportunities". */
export function humaniseId(id: string): string {
  const words = id.replace(/[-_]+/g, ' ').trim()
  return words.charAt(0).toUpperCase() + words.slice(1)
}

export const routineTitle = (r: KithRoutine) => r.name ?? humaniseId(r.id)

const UNITS: [string, number][] = [['day', 86400], ['hour', 3600], ['minute', 60], ['second', 1]]

/** An interval as seconds: a number is seconds; "2h", "90m", "30s", "1d" are read; anything else is null. */
export function intervalSeconds(every: number | string): number | null {
  if (typeof every === 'number') return every > 0 ? every : null
  const m = /^\s*(\d+(?:\.\d+)?)\s*([smhd])?/i.exec(every)
  if (!m) return null
  const scale = { s: 1, m: 60, h: 3600, d: 86400 }[(m[2] ?? 's').toLowerCase() as 's' | 'm' | 'h' | 'd']
  const seconds = Number(m[1]) * scale
  return seconds > 0 ? seconds : null
}

function everyWords(seconds: number): string {
  for (const [name, size] of UNITS) {
    if (seconds % size === 0) {
      const n = seconds / size
      return n === 1 ? `Every ${name}` : `Every ${n} ${name}s`
    }
  }
  return `Every ${seconds} seconds`
}

const clock = (h: number, m: number) => `${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}`

/** A simple cron in plain words; anything else comes back as the cron itself. */
export function cronWords(cron: string): string {
  const f = cron.trim().split(/\s+/)
  if (f.length !== 5) return cron
  const [min, hour, dom, mon, dow] = f as [string, string, string, string, string]
  if (dom !== '*' || mon !== '*') return cron
  const step = /^\*\/(\d+)$/.exec(min)
  if (step && hour === '*' && dow === '*' && Number(step[1]) > 0) return Number(step[1]) === 1 ? 'Every minute' : `Every ${step[1]} minutes`
  if (!/^\d+$/.test(min) || Number(min) > 59) return cron
  if (hour === '*' && dow === '*') return min === '0' ? 'Hourly' : `Hourly at :${min.padStart(2, '0')}`
  if (!/^\d+$/.test(hour) || Number(hour) > 23) return cron
  if (dow === '*') return `Daily at ${clock(Number(hour), Number(min))}`
  if (dow === '1-5') return `Weekdays at ${clock(Number(hour), Number(min))}`
  return cron
}

/** "3 Dec 09:00". */
export const onceWords = (at: number) => {
  const d = new Date(at)
  return `${d.getDate()} ${d.toLocaleString('en-GB', { month: 'short' })} ${clock(d.getHours(), d.getMinutes())}`
}

/** The cadence line: the cron in words, "Every 2 hours", or "Once, 3 Dec 09:00". */
export function cadenceWords(r: KithRoutine): string {
  if (r.cron) return cronWords(r.cron)
  const t = r.trigger
  if (!t) return 'No schedule'
  if (t.type === 'cron') return cronWords(t.expr)
  if (t.type === 'interval') {
    const s = intervalSeconds(t.every)
    return s ? everyWords(s) : `Every ${t.every}`
  }
  return `Once, ${onceWords(t.at)}`
}

/** The host's routine triggers (what `routineSchedule` hydrates a draft from) for a routine being edited. */
export function draftTriggers(r: KithRoutine, zone: string): Record<string, unknown>[] {
  const t = r.trigger
  if (r.cron) return [{ type: 'cron', expression: r.cron, timeZone: r.tz ?? zone }]
  if (!t) return []
  if (t.type === 'cron') return [{ type: 'cron', expression: t.expr, timeZone: t.tz ?? r.tz ?? zone }]
  if (t.type === 'interval') {
    const s = intervalSeconds(t.every)
    return s ? [{ type: 'interval', seconds: Math.round(s) }] : []
  }
  return [{ type: 'once', at: t.at }]
}

export function runResult(status: string | null): string {
  switch (status) {
    case 'done': return 'Done'
    case 'failed': return 'Failed'
    case 'cancelled': return 'Cancelled'
    case 'running': return 'Running'
    case 'queued': return 'Queued'
    default: return status ? status.charAt(0).toUpperCase() + status.slice(1) : 'Ran'
  }
}

export const whenWords = (ms: number) => new Date(ms).toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' })

/** The last run line: its result and when, "Running now", or null (never ran). */
export function lastRunWords(r: KithRoutine): string | null {
  if (r.lastStatus === 'running') return 'Running now'
  if (r.lastStatus === 'queued') return 'Queued'
  if (r.lastRun === null) return null
  return `${runResult(r.lastStatus)} · ${whenWords(r.lastRun)}`
}

/** A new routine's id: a slug of its name with a short suffix, since a bare slug may name an existing job. */
export function newRoutineId(name: string, suffix = Math.random().toString(36).slice(2, 6)): string {
  const slug = name.toLowerCase().normalize('NFKD').replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 32)
  return `${slug || 'routine'}-${suffix}`
}
