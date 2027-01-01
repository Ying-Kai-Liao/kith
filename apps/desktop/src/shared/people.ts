/** People the owner invited (host methods `people`, `invites`, `audit`; serve/host/src/api/people.rs). */

import { readableName, shownName } from './person-name.ts'

export type Role = 'member' | 'guest'
/** What the connected Mac says this account is: from the cloud's computer rows. */
export type ComputerRole = 'owner' | 'member'

export interface PersonDevice {
  key: string
  name: string | null
  platform: string | null
  lastSeenAt: number | null
  connected: boolean
}

export interface GroupProject {
  project: string
  room: string
  roomName: string
}

export interface Person {
  personId: string
  /** What the owner is shown: the account's name, else the typed one, else "A guest". */
  name: string
  /** The name the owner typed, when the account's differs. Absent from a host before names: it can't be changed there. */
  typedName?: string | null
  /** The account bound to this person, or the contact's account for a person made by a share before the first Open. Absent from a host before shares. */
  userId?: string | null
  /** The word the group knows them by; picks their drawn face. Absent from a host before photos. */
  key?: string | null
  /** The hash of their profile photo, only when the host holds it. */
  photo?: string | null
  /** Their drawn face's colour, 0 to 7, from their account: the same on every screen. */
  sky?: number | null
  /** Agents on the person's own membership rows: the ones Edit access changes. */
  agents: Record<string, Role>
  /** Agents everyone holds (the `*` row). Shown, never edited per person, never sent back as theirs. */
  everyoneAgents: Record<string, Role>
  /** Null for a person made only in kith-auth (from the terminal). */
  createdAt: number | null
  projects: string[]
  /** Projects a group room shares with them, derived live by the host; read-only, never sent back as `projects`. Absent from an older host. */
  groupProjects?: GroupProject[]
  joined: boolean
  openInvites: number
  devices: PersonDevice[]
  /** Bots this person invites start without waiting for the owner. */
  autoBots: boolean
  /** The chat apps they linked (telegram, discord, slack). Absent from a host that doesn't say. */
  chats?: string[]
  /** The owner revoked them; Restore access undoes it. False from a host that doesn't say. */
  revoked: boolean
}

export interface PendingInvite {
  inviteId: string
  personId: string
  agents: Record<string, Role>
  createdAt: number
  expiresAt: number
  usedAt: number | null
  revokedAt: number | null
  /** The group rooms this invite adds the person to, and whether each part is done (absent from a host before rooms with people). */
  rooms?: { room: string; done: boolean }[]
}

export interface CreatedInvite {
  inviteId: string
  link: string
  expiresAt: number
  personId: string
}

export interface AuditRow {
  id: number
  at: number
  personId: string
  method: string
  target: string | null
  allowed: boolean
}

const rec = (v: unknown): Record<string, unknown> => (v && typeof v === 'object' ? (v as Record<string, unknown>) : {})
const list = (v: unknown): unknown[] => (Array.isArray(v) ? v : [])
const str = (v: unknown): string => (typeof v === 'string' ? v : '')
const num = (v: unknown): number | null => (typeof v === 'number' ? v : null)

function roles(v: unknown): Record<string, Role> {
  const out: Record<string, Role> = {}
  for (const [agent, role] of Object.entries(rec(v))) out[agent] = role === 'member' ? 'member' : 'guest'
  return out
}

export function parsePeople(raw: unknown): Person[] {
  return list(rec(raw).people).map((p) => {
    const r = rec(p)
    return {
      personId: str(r.personId),
      name: shownName(r.name),
      // Only a host that knows `setPersonName` sends the key at all (null when both names agree).
      ...('typedName' in r ? { typedName: readableName(r.typedName) } : {}),
      userId: str(r.userId) || null,
      ...(str(r.key) ? { key: str(r.key) } : {}),
      ...(str(r.photo) ? { photo: str(r.photo) } : {}),
      agents: roles(r.agents),
      everyoneAgents: roles(r.everyoneAgents),
      createdAt: num(r.createdAt),
      projects: list(r.projects).map(str),
      groupProjects: list(r.groupProjects).map((g) => ({ project: str(rec(g).project), room: str(rec(g).room), roomName: str(rec(g).roomName) })).filter((g) => g.project),
      joined: r.joined === true,
      openInvites: num(r.openInvites) ?? 0,
      autoBots: r.autoBots === true,
      revoked: r.revoked === true,
      ...(Array.isArray(r.chats) ? { chats: list(r.chats).map(str) } : {}),
      devices: list(r.devices).map((d) => {
        const x = rec(d)
        return { key: str(x.key), name: str(x.name) || null, platform: str(x.platform) || null, lastSeenAt: num(x.lastSeenAt), connected: x.connected === true }
      }),
    }
  })
}

export function parseInvites(raw: unknown): PendingInvite[] {
  return list(rec(raw).invites).map((i) => {
    const r = rec(i)
    return {
      inviteId: str(r.inviteId),
      personId: str(r.personId),
      agents: roles(r.agents),
      createdAt: num(r.createdAt) ?? 0,
      expiresAt: num(r.expiresAt) ?? 0,
      usedAt: num(r.usedAt),
      revokedAt: num(r.revokedAt),
      ...(Array.isArray(r.rooms) ? { rooms: list(r.rooms).map((x) => ({ room: str(rec(x).room), done: rec(x).done === true })) } : {}),
    }
  })
}

/** Invites someone can still accept. */
export const isOpenInvite = (i: PendingInvite, now: number) => !i.usedAt && !i.revokedAt && i.expiresAt > now

export function parseCreatedInvite(raw: unknown): CreatedInvite {
  const r = rec(raw)
  return { inviteId: str(r.inviteId), link: str(r.link), expiresAt: num(r.expiresAt) ?? 0, personId: str(r.personId) }
}

export function parseAudit(raw: unknown): AuditRow[] {
  return list(rec(raw).audit).map((a) => {
    const r = rec(a)
    return { id: num(r.id) ?? 0, at: num(r.at) ?? 0, personId: str(r.personId), method: str(r.method), target: str(r.target) || null, allowed: r.allowed === true }
  })
}

/** Settings pages by role. Someone invited to a Mac sees only what is theirs: no computers, devices, connectors, voice keys or updates. */
export function pagesFor<T extends string>(role: ComputerRole, all: readonly T[], ownerOnly: readonly T[]): T[] {
  return role === 'owner' ? [...all] : all.filter((p) => !ownerOnly.includes(p))
}

/** Group-derived projects as read-only rows: one per project, naming every group that gives it ("via A, B"). */
export function groupProjectRows(person: Pick<Person, 'groupProjects'>): { project: string; via: string }[] {
  const byProject = new Map<string, string[]>()
  for (const g of person.groupProjects ?? []) {
    const names = byProject.get(g.project) ?? []
    const name = g.roomName || g.room
    if (!names.includes(name)) names.push(name)
    byProject.set(g.project, names)
  }
  return [...byProject].map(([project, names]) => ({ project, via: `via ${names.join(', ')}` }))
}
