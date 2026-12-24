import { ago, type AccessGrant } from './kith-info.ts'
import type { KeyRow } from './secret-card.ts'
import type { AgentPeople } from './usage-limits.ts'

/** The owner's service accounts and keys this agent holds (`listKeys` rows whose `agents` include it). */
export const agentKeys = (keys: KeyRow[], agent: string): KeyRow[] => keys.filter((k) => k.agents.includes(agent))

/** "notion · library": the account row's text. */
export const accountText = (k: Pick<KeyRow, 'service' | 'profile' | 'account'>): string => `${k.service} · ${k.account || k.profile}`

/** A key's name: the variables it sets, else its account. */
export const keyName = (k: Pick<KeyRow, 'vars' | 'account'>): string => k.vars.join(', ') || k.account

/** "Keychain · last used 2 h ago", or "Keychain · never used". */
export function keyDetail(k: Pick<KeyRow, 'lastUsed'>, now = Date.now()): string {
  const at = k.lastUsed ? Date.parse(k.lastUsed) : NaN
  return `Keychain · ${Number.isNaN(at) ? 'never used' : `last used ${ago(at, now)}`}`
}

export interface PersonGrants {
  person: string
  name: string
  grants: AccessGrant[]
}

/** The agent's grants by person, in the order each person first appears. */
export function groupGrants(grants: AccessGrant[]): PersonGrants[] {
  const by = new Map<string, PersonGrants>()
  for (const g of grants) {
    const hit = by.get(g.person)
    if (hit) {
      hit.grants.push(g)
      if (!hit.name && g.name) hit.name = g.name
    } else by.set(g.person, { person: g.person, name: g.name, grants: [g] })
  }
  return [...by.values()]
}

/** A person's heading: their name, "Everyone" for the `*` row, else their id. */
export const personTitle = (p: Pick<PersonGrants, 'person' | 'name'>): string => (p.person === '*' ? 'Everyone' : p.name || p.person)

/** A website every guest of the agent may connect to: the Websites section's rows, which People leaves out. */
const isGuestSite = (g: AccessGrant): boolean => g.kind === 'domain' && g.person === '*'

export const guestSites = (grants: AccessGrant[]): AccessGrant[] => grants.filter(isGuestSite)

/** Who the agent is shared with, as far as the app can tell: the ids `agentPeople` keeps a budget for. */
export const budgetPeople = (people: AgentPeople | null): string[] => Object.keys(people?.budgets ?? {}).filter((id) => id !== 'owner' && id !== '*')

/**
 * The People section: everyone with a grant, then everyone who only has the agent. The ledger holds extra grants only, so
 * a person with none shows up through their budget alone. `known` names those the ledger doesn't.
 */
export function peopleGroups(grants: AccessGrant[], people: AgentPeople | null, known: { personId: string; name: string }[]): PersonGrants[] {
  const groups = groupGrants(grants.filter((g) => !isGuestSite(g)))
  for (const person of budgetPeople(people)) if (!groups.some((g) => g.person === person)) groups.push({ person, name: '', grants: [] })
  return groups.map((g) => (g.name ? g : { ...g, name: known.find((k) => k.personId === g.person)?.name ?? '' }))
}

/** Websites shows once someone else has the agent or the owner added a site: the package's own sites alone don't bring it up. */
export const websitesShown = (sites: AccessGrant[], people: AgentPeople | null): boolean =>
  budgetPeople(people).length > 0 || sites.some((s) => s.approvedBy !== 'package')

// kith_guard's DOMAIN: a plain host name, no wildcard, address or port.
const HOST = /^(?=.{1,253}$)([a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]([a-z0-9-]{0,61}[a-z0-9])?$/

/**
 * What was typed into Add a website: the exact host it names (null when it is no plain address) and whether it was a
 * link, for the button's label. Only for the sheet's words; the host decides what it takes.
 */
export function readSite(text: string): { host: string | null; link: boolean } {
  const raw = text.trim()
  const scheme = /^https?:\/\//i.test(raw)
  const link = scheme || /[/?#]/.test(raw)
  let host = raw
  if (link) {
    try {
      host = new URL(scheme ? raw : `https://${raw}`).hostname
    } catch {
      return { host: null, link }
    }
  }
  host = host.toLowerCase().replace(/\.$/, '')
  return { host: HOST.test(host) ? host : null, link }
}

/** A host's refusal for a member (403) or its lack of the method (404): the section stays hidden. */
export const accessHidden = (error: unknown): boolean => {
  const status = (error as { status?: number } | null)?.status
  return status === 403 || status === 404 || /unknown method/i.test((error as { message?: string } | null)?.message ?? '')
}

/** One thing "Always allow" remembered for an agent in auto mode (`allowedRules`). */
export interface AllowedRule {
  id: string
  rule: string
  kind: 'rule' | 'prose'
  reason: string
  added: string | null
}

export interface AllowedList {
  rules: AllowedRule[]
  /** Set when the file could not be read whole; the rules that could be read are still in `rules`. */
  error: string | null
}

/** `allowedRules`' answer as rows; anything that is not a rule with an id is dropped. */
export function parseAllowed(raw: unknown): AllowedList {
  const o = (raw ?? {}) as { allowed?: unknown; error?: unknown }
  const list = Array.isArray(o.allowed) ? o.allowed : []
  const rules = list.flatMap((r): AllowedRule[] => {
    const e = r as Record<string, unknown>
    if (typeof e?.id !== 'string' || typeof e.rule !== 'string' || !e.rule) return []
    return [{
      id: e.id,
      rule: e.rule,
      kind: e.kind === 'prose' ? 'prose' : 'rule',
      reason: typeof e.reason === 'string' ? e.reason : '',
      added: typeof e.added === 'string' && !Number.isNaN(Date.parse(e.added)) ? e.added : null,
    }]
  })
  return { rules, error: typeof o.error === 'string' && o.error ? o.error : null }
}

const PROSE = /with (\S+): ([\s\S]*)\. It is allowed/

/** The action a sentence rule allows, as "Bash: ls /tmp": the tool and the main field of its input. */
function proseAction(rule: string): string | null {
  const m = PROSE.exec(rule)
  if (!m) return null
  let shown = m[2]!
  try {
    const input = JSON.parse(shown) as Record<string, unknown>
    const main = ['command', 'file_path', 'path', 'url', 'pattern'].map((k) => input[k]).find((v) => typeof v === 'string')
    shown = typeof main === 'string' ? main : shown
  } catch { /* not JSON: show it as it is */ }
  return `${m[1]}: ${shown}`
}

/** A permission rule as it is; a sentence shown as the action it allows, cut to one short line. */
export function ruleText(r: Pick<AllowedRule, 'rule' | 'kind'>, max = 90): string {
  if (r.kind === 'rule') return r.rule
  const text = proseAction(r.rule) ?? r.rule
  return text.length <= max ? text : `${text.slice(0, max - 1).trimEnd()}…`
}

/** "Blocked: [Data Exfiltration] · 2 h ago": why it was blocked, and when it was remembered. */
export function ruleDetail(r: Pick<AllowedRule, 'reason' | 'added'>, now = Date.now()): string {
  const parts = [r.reason ? `Blocked: ${r.reason}` : '', r.added ? ago(Date.parse(r.added), now) : '']
  return parts.filter(Boolean).join(' · ')
}
