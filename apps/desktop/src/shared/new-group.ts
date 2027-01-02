// Making a group with people in it (designer SPEC "People in a new group"; the same rules as KithKit's NewGroup.swift): what
// each row says, who gets which agent, the suggested name, the request id, and the card for who isn't in yet. Pure.
import type { Person, Role } from './people.ts'
import { calledName } from './person-name.ts'
import { joinNames, missingFor, type RoomAgent } from './room-people.ts'

/** "Ines" for "Ines Duarte": how the sentences here call a person. A name with no space stays whole. */
const called = (name: string): string => {
  const known = calledName(name)
  return known === name ? name.trim().split(/\s+/)[0]! : known
}
const capital = (s: string) => `${s.charAt(0).toUpperCase()}${s.slice(1)}`

/** The suggested name: agents only, since everyone in the group reads it. One agent is never just its name, which is its own chat. */
export const suggestedName = (agents: readonly string[]): string => (agents.length === 1 ? `${agents[0]} group` : agents.join(', '))

/** The people a new group can take, the ones seen last first. */
export function pickablePeople(people: readonly Person[]): Person[] {
  const seen = (p: Person) => Math.max(0, ...p.devices.map((d) => (d.connected ? Infinity : (d.lastSeenAt ?? 0))))
  return people.filter((p) => !p.revoked).map((p) => ({ p, at: seen(p) })).sort((a, b) => (a.at === b.at ? 0 : b.at - a.at)).map((x) => x.p)
}

const names = (agents: readonly RoomAgent[]) => joinNames(agents.map((a) => a.name))

/** Under a picked person: what Create gives them. Null when they have it all. */
export const getsLine = (missing: readonly RoomAgent[]): string | null => (missing.length ? `Gets ${names(missing)}` : null)
/** Under a person not picked yet. */
export const lacksLine = (missing: readonly RoomAgent[]): string | null => (missing.length ? `Doesn't have ${names(missing)}` : null)
/** The Mac's row above the fields: "Ines gets finance"; no name is the new person. */
export const getsSentence = (name: string | null, missing: readonly RoomAgent[]): string => `${name === null ? 'New person' : capital(called(name))} gets ${names(missing)}`

/** The caption under People. `picked` are the people chosen by name, `link` whether a new person is. */
export function peopleNote(picked: readonly Person[], agents: readonly RoomAgent[], link: boolean): string | null {
  const getting = picked.map((p) => ({ p, missing: missingFor(p, agents) })).filter((x) => x.missing.length)
  const said: string[] = []
  if (getting.length === 1) said.push(`${capital(called(getting[0]!.p.name))} can then use ${names(getting[0]!.missing)} in a 1:1 too.`)
  else if (getting.length) said.push('They can then use the agents they get in a 1:1 too.')
  if (picked.length) said.push("People see only what's said after joining. Every card comes to you.")
  if (link) said.push('You get a link to send once the group is made. It works once, for 7 days.')
  return said.length ? said.join(' ') : null
}

export const outsideBotNote = (bot: string) => `People can't join a group with an outside bot. Remove ${bot} to add people.`

/** One id per new group: kept over every try of the same Create, so a lost answer makes no second group; new agents or a new name are another group. */
export interface GroupRequest {
  id: string
  made: string
}
export function groupRequest(before: GroupRequest | null, members: readonly string[], name: string, newId: () => string = () => crypto.randomUUID()): GroupRequest {
  const made = JSON.stringify([[...members].sort(), name])
  return before?.made === made ? before : { id: newId(), made }
}

/** A person picked for the group, and what the row said they get. */
export interface Joining {
  personId: string
  name: string
  gives: RoomAgent[]
  role: Role
  /** Giving comes first: someone it failed for is not added. */
  step: 'give' | 'add' | 'in'
  /** Why the step failed, null while it has not. */
  failed: string | null
}

/** What picking these people means once the group is made. */
export const joiningOf = (picked: readonly Person[], agents: readonly RoomAgent[], roles: Readonly<Record<string, Role>>): Joining[] =>
  picked.map((p) => {
    const gives = missingFor(p, agents)
    return { personId: p.personId, name: p.name, gives, role: roles[p.personId] ?? 'guest', step: gives.length ? 'give' : 'add', failed: null }
  })

/**
 * The roles to save to give someone what their row named: added to what they hold now (`person`, read again just before),
 * and never lowering it. Null when they have it all by now.
 */
export function rolesToGive(person: Person, j: Pick<Joining, 'gives' | 'role'>): Record<string, Role> | null {
  const missing = missingFor(person, j.gives)
  return missing.length ? { ...person.agents, ...Object.fromEntries(missing.map((a) => [a.id, j.role])) } : null
}

/** The card above the box: who isn't in yet and why, in one card for all. Null when everybody is in. */
export function notInCard(all: readonly Joining[], linkFailed: string | null): { title: string; lines: string[] } | null {
  const out = all.filter((j) => j.failed !== null)
  const lines = out.map((j) => {
    if (j.step === 'give') return `Couldn't give ${called(j.name)} ${names(j.gives)}. ${j.failed}`
    return j.gives.length ? `${capital(called(j.name))} can use ${names(j.gives)} now, but couldn't join.` : j.failed!
  })
  const link = "Couldn't make the invite link"
  if (!out.length) return linkFailed === null ? null : { title: link, lines: [linkFailed] }
  if (linkFailed !== null) lines.push(`${link}. ${linkFailed}`)
  return { title: `${capital(joinNames(out.map((j) => called(j.name))))} ${out.length === 1 ? "isn't" : "aren't"} in the group yet`, lines: [...new Set(lines)] }
}

/** Under the link: what opening it does. */
export const linkJoins = (group: string, agents: readonly RoomAgent[]): string => `Whoever opens it joins ${group} and gets ${names(agents)}.`
