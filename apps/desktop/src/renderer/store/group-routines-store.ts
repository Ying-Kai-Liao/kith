import type { Received, RoomRole, RoomRoutine as WireRoutine, RoomRoutineOp, RoomRoutineRun as WireRun, RoomRoutineSaveParams, RoutineLastRun as WireLastRun } from '@shared/host-contract.gen'
import { isUnsupportedHost } from '@shared/kith-info'
import { Observable } from '../lib/observable'
import type { BotStore } from './bot-store'

// What the app reads: a run state this version doesn't know arrives as 'unknown'.
export type RoomRoutine = Received<WireRoutine>
export type RoomRoutineRun = Received<WireRun>
type RoutineLastRun = Received<WireLastRun>

const message = (e: unknown) => (e instanceof Error ? e.message : typeof e === 'object' && e && 'message' in e ? String(e.message) : String(e))

/** What the host says until it can run group routines (R3); on it the Routines sections hide and Roles stay. */
export const GROUP_ROUTINES_UNAVAILABLE = 'Group routines are not available yet'

export const routinesUnavailable = (e: unknown) => isUnsupportedHost(e) || /not available yet/i.test(message(e))

/** The role's name for words: the host's spelling, or its id said as a name when no one holds it (the list has held roles only). */
export function roleName(id: string, roles: RoomRole[]): string {
  const held = roles.find((r) => r.id === id)
  if (held) return held.name
  const words = id.replace(/[-_]+/g, ' ').trim()
  return words.charAt(0).toUpperCase() + words.slice(1)
}

/** The roles an agent holds, lead first as the host lists them. */
export const rolesHeldBy = (roles: RoomRole[], botId: string) => roles.filter((r) => r.holder === botId)

/** The line under an agent's name: its roles, or null for none. */
export function roleLine(roles: RoomRole[], botId: string): string | null {
  const held = rolesHeldBy(roles, botId)
  return held.length ? held.map((r) => r.name).join(', ') : null
}

/** A routine's holder now: the routine's own word (the host judged it); null means nobody holds the role. */
export const holderOf = (routine: RoomRoutine): string | null => routine.holder ?? null

/** Roles a routine needs and nobody holds, once each in the order the routines come: they take a row among the agents. */
export function unheldRoles(routines: RoomRoutine[], roles: RoomRole[]): { id: string; name: string }[] {
  const seen = new Map<string, string>()
  for (const r of routines) if (!holderOf(r) && !seen.has(r.role)) seen.set(r.role, roleName(r.role, roles))
  return [...seen].map(([id, name]) => ({ id, name }))
}

/** How many routines use a role (the role sheet's "1 routine"). */
export const routinesOfRole = (routines: RoomRoutine[], role: string) => routines.filter((r) => r.role === role).length

const stateWord = (state: RoutineLastRun['state']) => (state === 'unknown' ? 'ran' : state)

/** "done Mon", "skipped 18 Dec", "running now": the last run in a row's second line. */
export function lastRunWords(last: RoutineLastRun | null | undefined, now = Date.now()): string | null {
  if (!last) return null
  if (last.state === 'running') return 'running now'
  if (last.state === 'queued') return 'queued'
  const recent = now - last.at < 6 * 86_400_000
  const day = new Date(last.at).toLocaleDateString(undefined, recent ? { weekday: 'short' } : { day: 'numeric', month: 'short' })
  return `${stateWord(last.state)} ${day}`
}

/** A row's line: "Researcher · done Fri", or who is missing. */
export function routineLine(routine: RoomRoutine, roles: RoomRole[], now = Date.now()): string {
  const name = roleName(routine.role, roles)
  if (!holderOf(routine)) return `Nobody is ${name}`
  const last = lastRunWords(routine.lastRun, now)
  return last ? `${name} · ${last}` : name
}

/** A run in the page's Last runs: who ran it and how it went ("lab", "lab · failed", "Skipped · Nobody holds the role"). */
export function runLine(run: RoomRoutineRun, agentName: (id: string) => string | null): string {
  const who = run.agent ? agentName(run.agent) : null
  if (run.state === 'done' && who) return who
  const state = stateWord(run.state)
  const detail = run.detail ? ` · ${run.detail}` : ''
  return who ? `${who} · ${state}${detail}` : `${state[0]!.toUpperCase()}${state.slice(1)}${detail}`
}

/** One group room's roles and routines, as the owner sees them. */
export class GroupRoutinesModel extends Observable {
  /** Roles someone holds. Empty before the first answer and for a host before roles. */
  roles: RoomRole[] = []
  /** null until the host answered; false when it can't run group routines yet (the Routines sections hide, the Roles stay). */
  routinesAvailable: boolean | null = null
  routines: RoomRoutine[] = []
  error: string | null = null
  /** Keys of changes in flight: a second tap on the same one does nothing. */
  working = new Set<string>()

  constructor(private store: BotStore, readonly room: string) {
    super()
  }

  private get client() {
    return this.store.connection.kind === 'online' && this.store.isOwner ? this.store.client : null
  }

  /** Reads roles, then routines (unless the host said it has none). */
  async load() {
    const client = this.client
    if (!client) return
    try {
      this.roles = (await client.callHost('roomRoles', { room: this.room })).roles
    } catch (e) {
      if (!isUnsupportedHost(e)) this.error = message(e)
    }
    if (this.routinesAvailable !== false) {
      try {
        this.routines = (await client.callHost('roomRoutines', { room: this.room })).routines
        this.routinesAvailable = true
      } catch (e) {
        if (routinesUnavailable(e)) {
          this.routinesAvailable = false
          this.routines = []
        } else this.error = message(e)
      }
    }
    this.changed()
  }

  private async once<T>(key: string, work: () => Promise<T>): Promise<T | null> {
    if (this.working.has(key)) return null
    this.working.add(key)
    this.error = null
    this.changed()
    try {
      return await work()
    } catch (e) {
      if (routinesUnavailable(e) && !key.startsWith('role:')) this.routinesAvailable = false
      this.error = message(e)
      return null
    } finally {
      this.working.delete(key)
      this.changed()
    }
  }

  /** Gives a role to an agent, or takes it back (agent null). The answer is the room's whole list, so it is shown as it comes. */
  async setRole(role: string, agent: string | null): Promise<boolean> {
    const client = this.client
    if (!client) return false
    const answer = await this.once(`role:${role}`, () => client.callHost('setRoomRole', { room: this.room, role, agent }))
    if (!answer) return false
    this.roles = answer.roles
    this.changed()
    if (this.routinesAvailable) await this.load()
    return true
  }

  /** Saves a routine; true when it went through (the reason is in `error` otherwise). */
  async save(params: Omit<RoomRoutineSaveParams, 'room'>): Promise<boolean> {
    const client = this.client
    if (!client) return false
    const answer = await this.once(`save:${params.id ?? 'new'}`, () => client.callHost('roomRoutineSave', { ...params, room: this.room }))
    if (!answer) return false
    await this.load()
    return true
  }

  async op(id: string, op: RoomRoutineOp): Promise<boolean> {
    const client = this.client
    if (!client) return false
    const answer = await this.once(`op:${id}`, () => client.callHost('roomRoutine', { room: this.room, id, op }))
    if (!answer) return false
    await this.load()
    return true
  }

  async runs(id: string, limit = 5): Promise<RoomRoutineRun[]> {
    const client = this.client
    if (!client) return []
    try {
      return (await client.callHost('roomRoutineRuns', { room: this.room, id, limit })).runs
    } catch {
      return []
    }
  }
}

const models = new WeakMap<BotStore, Map<string, GroupRoutinesModel>>()

export function groupRoutinesFor(store: BotStore, room: string): GroupRoutinesModel {
  let rooms = models.get(store)
  if (!rooms) models.set(store, (rooms = new Map()))
  let model = rooms.get(room)
  if (!model) rooms.set(room, (model = new GroupRoutinesModel(store, room)))
  return model
}
