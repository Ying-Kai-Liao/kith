import { ShareEventValues, type ShareEvent, type ShareEventAgent, type ShareLevel, type ShareSystemEvent } from './host-contract.gen.ts'
import { calledName, ownerName, sentenceName } from './person-name.ts'

/**
 * Add people and share an agent (design 2026-12-06-people-share): the words, link parsing, what a person-chat `system`
 * event is believed from, and how share events fold into one card per share. Pure; the screens and stores call it.
 * No pronouns in any line: a name, "you", or nothing.
 */

// ---- Add people ----

/** One line for every code that can't be used: the cloud's one 404 tells unknown, reset and removed apart no better. */
export const NOT_FOUND_LINE = "That code doesn't work. Ask for a new one."
export const OWN_CODE_LINE = "That's your own code."
export const NOT_LINK_LINE = "That isn't a Kith link."
export const ADD_FAILED_LINE = "Couldn't add. Check your connection and try again."

/** Letters, digits, `_` and `-`, exactly 22 (16 random bytes, base64url). Not a regex `$`: that also matches before a trailing newline. */
export const isCode = (s: string): boolean => s.length === 22 && /^[A-Za-z0-9_-]+$/.test(s) && !s.includes('\n')

export type ContactLinkRead = { kind: 'code'; code: string } | { kind: 'badCode' } | { kind: 'notLink' }

/**
 * What a pasted text is: `https://kithbot.app/p/<code>` or `kith://contact?code=<code>`. Nothing else in the URL (query,
 * fragment) is read. A link shaped like one of ours with an odd code is `badCode`; anything else is `notLink`.
 */
export function readContactLink(text: string, schemes: readonly string[] = ['kith']): ContactLinkRead {
  let url: URL
  try {
    url = new URL(text.trim())
  } catch {
    return { kind: 'notLink' }
  }
  const scheme = url.protocol.replace(/:$/, '').toLowerCase()
  let code: string | null = null
  if (scheme === 'https') {
    if (url.hostname.toLowerCase() !== 'kithbot.app') return { kind: 'notLink' }
    const m = /^\/p\/([^/]*)\/?$/.exec(url.pathname)
    if (!m) return { kind: 'notLink' }
    code = m[1] ?? ''
  } else if (schemes.some((s) => s.toLowerCase() === scheme)) {
    // `kith://contact?code=...` reads as host "contact"; some platforms deliver `kith:contact?...`.
    const where = (url.hostname || url.pathname.replace(/^\/+/, '')).toLowerCase().replace(/\/+$/, '')
    if (where !== 'contact') return { kind: 'notLink' }
    code = url.searchParams.get('code') ?? ''
  } else {
    return { kind: 'notLink' }
  }
  return isCode(code) ? { kind: 'code', code } : { kind: 'badCode' }
}

/** The words under a code's QR and on the link a person sends. */
export const scanLine = (name: string | null) => (name ? `Scan to add ${name} on Kith` : 'Scan to add me on Kith')

/** The words for being added by someone with no name: no word for them at all. */
const ADDED_AS_CONTACT = 'You were added as a contact'
const nameless = (name: string) => calledName(name) === 'this person'

/** The line in the other person's chat after an add: where the code came from. `via` is the adder's say-so. */
export const addedYouLine = (name: string, via: string | null | undefined) =>
  `${nameless(name) ? ADDED_AS_CONTACT : `${name} added you`} · ${via === 'scan' ? 'From your code' : 'From your link'}`
export const youAddedLine = (name: string) => `You added ${calledName(name)} · now`
/** The line after a chat that was ended is open again. */
export const addedBackLine = (name: string, byMe: boolean) =>
  byMe ? `You added ${calledName(name)} back` : nameless(name) ? 'You were added back' : `${name} added you back`

/** The fallback text of the sealed contactAdded message, for an app that doesn't know the event. */
export const contactAddedText = (myName: string | null) => {
  const said = ownerName(myName)
  return said ? `${said} added you` : ADDED_AS_CONTACT
}
/** A stored fallback text that named nobody: this one's, or an older app's. It is never shown where the event is known. */
export const namelessAddedText = (text: string) => text === ADDED_AS_CONTACT || text === 'A guest added you' || text === 'Someone added you'

// ---- the sealed `system` slot ----

const EVENTS: readonly string[] = ShareEventValues
const isLevel = (v: unknown): v is ShareLevel => v === 'ask' || v === 'work'
const str = (v: unknown): string | null => (typeof v === 'string' && v !== '' ? v : null)
const rec = (v: unknown): Record<string, unknown> | null => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : null)

/** The sealed body's `system` as a share event, or null for anything else (agentJoined, an event this version doesn't know). */
export function readShareEvent(raw: unknown): ShareSystemEvent | null {
  const r = rec(raw)
  const event = r && str(r.event)
  const ofUser = r && str(r.ofUser)
  if (!r || !event || !ofUser || !EVENTS.includes(event)) return null
  const agents = Array.isArray(r.agents)
    ? r.agents.flatMap((a): ShareEventAgent[] => {
        const x = rec(a)
        const agent = x && str(x.agent)
        if (!x || !agent) return []
        return [{ agent, name: str(x.name) ?? agent, level: isLevel(x.level) ? x.level : 'ask', line: str(x.line) }]
      })
    : null
  return {
    event: event as ShareEvent,
    ofUser,
    card: str(r.card),
    agents,
    computerId: str(r.computerId),
    inviteId: str(r.inviteId),
    token: str(r.token),
    expiresAt: typeof r.expiresAt === 'number' ? r.expiresAt : null,
    via: str(r.via),
  }
}

/** Who sealed a message: their account, and the computer when the sender key is `computer:<id>` (a phone or browser has none). */
export interface Sealer {
  userId: string
  computerId: string | null
}

/** What is already known about a card when a later event names it. */
export interface CardFacts {
  /** The account that shared it (the agentShared's ofUser). */
  owner: string
  /** The computer that made it. */
  computerId: string | null
}

/**
 * Whether the event is believed. A message the app can't believe shows its fallback `text` and nothing else.
 *  - contactAdded: when `ofUser` is the sealing account (it only picks words).
 *  - agentShared: `ofUser` is the sealing account AND the sender is that account's computer whose id == event.computerId.
 *  - shareChanged, shareStopped: the same, for the computer of the card they name.
 *  - shareOpened: from the other account's app (a device of the account that did not share), never from a computer.
 *  - shareReopen: nobody reads it here; it is for the Mac.
 */
export function believed(event: ShareSystemEvent, sender: Sealer, card: CardFacts | null): boolean {
  if (event.ofUser !== sender.userId) return false
  switch (event.event) {
    case 'contactAdded':
      return true
    case 'agentShared':
      return !!event.card && sender.computerId !== null && sender.computerId === event.computerId
    case 'shareChanged':
    case 'shareStopped':
      return !!card && card.owner === sender.userId && sender.computerId !== null && sender.computerId === card.computerId
    case 'shareOpened':
      return !!card && card.owner !== sender.userId && sender.computerId === null
    case 'shareReopen':
      return false
  }
}

// ---- cards ----

export const levelName = (level: ShareLevel) => (level === 'work' ? 'Can work' : 'Can ask')
/** The owner's side: what the level lets <name> do. */
export const levelMeaning = (level: ShareLevel, name: string) => (level === 'work' ? `Does the work ${name} asks for, on your Mac.` : 'Answers questions. Asks you before changing anything.')
/** The receiver's side: what the level lets you do with the owner's agent. */
export const levelMeaningFor = (level: ShareLevel, owner: string) => (level === 'work' ? `Does the work you ask for, on ${owner}'s Mac.` : `Answers questions. Asks ${owner} before changing anything.`)

/** One agent of a card, with what the share events since did to it. */
export interface CardAgent extends ShareEventAgent {
  stopped: boolean
}

/** One share, whichever of its events arrived and in whichever order: keyed by the card id. */
export interface ShareCard {
  card: string
  /** The message that made the card: where it sits in the thread. */
  msgId: string
  at: number
  owner: string
  computerId: string
  agents: CardAgent[]
  inviteId: string | null
  token: string | null
  expiresAt: number | null
  /** When the other account's app first opened it (a shareOpened it was believed from). */
  openedAt: number | null
}

/** A chat message as the fold needs it. `event` is null for a message with no share event. */
export interface ShareLine {
  msgId: string
  /** The sender's own clock: what the card shows, never what orders events. */
  ts: number
  /** When the cloud took the message: the order events are folded in (a sender can't backdate it). Defaults to ts. */
  order?: number
  sealer: Sealer
  event: ShareSystemEvent | null
  text: string | null
}

export type ShareItem =
  /** The card of one share, at the place of its first message. */
  | { kind: 'card'; msgId: string; ts: number; card: string }
  /** "<name> added you · From your code". */
  | { kind: 'contactAdded'; msgId: string; ts: number; via: string | null }
  /** Part of a card, or one nobody reads here: nothing in the thread. */
  | { kind: 'folded'; msgId: string }
  /** Not believed, not known, or not an event: its text is what shows. */
  | { kind: 'text'; msgId: string }

/**
 * The cards of a thread and what each message is in it. Order is by time then id, so a late or doubled arrival changes
 * nothing: the second agentShared of a card (a re-send with a fresh invite) updates the card and gets no second one,
 * and an event naming a card that isn't there yet (or isn't believed) stays plain text.
 */
export function foldShares(lines: readonly ShareLine[]): { cards: Map<string, ShareCard>; items: Map<string, ShareItem> } {
  const cards = new Map<string, ShareCard>()
  const items = new Map<string, ShareItem>()
  const at = (l: ShareLine) => l.order ?? l.ts
  const sorted = [...lines].sort((a, b) => at(a) - at(b) || (a.msgId < b.msgId ? -1 : 1))
  for (const line of sorted) {
    const ev = line.event
    if (!ev) {
      items.set(line.msgId, { kind: 'text', msgId: line.msgId })
      continue
    }
    const known = ev.card ? cards.get(ev.card) : undefined
    const facts: CardFacts | null = known ? { owner: known.owner, computerId: known.computerId } : null
    if (!believed(ev, line.sealer, facts)) {
      items.set(line.msgId, ev.event === 'shareReopen' ? { kind: 'folded', msgId: line.msgId } : { kind: 'text', msgId: line.msgId })
      continue
    }
    switch (ev.event) {
      case 'contactAdded':
        items.set(line.msgId, { kind: 'contactAdded', msgId: line.msgId, ts: line.ts, via: ev.via ?? null })
        break
      case 'agentShared': {
        const id = ev.card!
        if (known) {
          // A re-send of the same card: a fresh invite or token, nothing else moves. Only the card's own account and
          // computer may re-send it; anyone else's event for this card id is plain text.
          if (known.owner !== ev.ofUser || known.computerId !== ev.computerId || known.computerId !== line.sealer.computerId) {
            items.set(line.msgId, { kind: 'text', msgId: line.msgId })
            break
          }
          known.inviteId = ev.inviteId ?? known.inviteId
          known.token = ev.token ?? known.token
          known.expiresAt = ev.expiresAt ?? known.expiresAt
          items.set(line.msgId, { kind: 'folded', msgId: line.msgId })
        } else {
          cards.set(id, {
            card: id, msgId: line.msgId, at: line.ts, owner: ev.ofUser, computerId: ev.computerId!,
            agents: (ev.agents ?? []).map((a) => ({ ...a, stopped: false })),
            inviteId: ev.inviteId ?? null, token: ev.token ?? null, expiresAt: ev.expiresAt ?? null, openedAt: null,
          })
          items.set(line.msgId, { kind: 'card', msgId: line.msgId, ts: line.ts, card: id })
        }
        break
      }
      case 'shareChanged':
        for (const a of ev.agents ?? []) {
          const row = known!.agents.find((x) => x.agent === a.agent)
          if (row) row.level = a.level
        }
        items.set(line.msgId, { kind: 'folded', msgId: line.msgId })
        break
      case 'shareStopped':
        for (const a of ev.agents ?? []) {
          const row = known!.agents.find((x) => x.agent === a.agent)
          if (row) row.stopped = true
        }
        items.set(line.msgId, { kind: 'folded', msgId: line.msgId })
        break
      case 'shareOpened':
        known!.openedAt ??= line.ts
        items.set(line.msgId, { kind: 'folded', msgId: line.msgId })
        break
    }
  }
  return { cards, items }
}

/** Every agent of the card is no longer shared. */
export const cardStopped = (c: ShareCard) => c.agents.length > 0 && c.agents.every((a) => a.stopped)

/** The agents' names as one phrase: "Designer", "Designer and Coder", "Designer, Coder and Pacer". */
export function namesOf(agents: readonly { name: string }[]): string {
  const names = agents.map((a) => a.name)
  return names.length <= 1 ? (names[0] ?? '') : `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`
}

/** The owner's side: "You shared Designer · Can ask". With several agents the levels are listed per agent. */
export function ownerCardLine(c: ShareCard): string {
  const live = c.agents.filter((a) => !a.stopped)
  if (live.length === 0) return `You stopped sharing ${namesOf(c.agents)}`
  const levels = new Set(live.map((a) => a.level))
  return `You shared ${namesOf(live)}${levels.size === 1 ? ` · ${levelName([...levels][0]!)}` : ''}`
}

/** "Ben opened it · 3:40 PM" (the time is the caller's: a clock string). */
export const openedLine = (name: string, time: string) => `${name} opened it · ${time}`

/** The receiver's side: "Kai shared Designer with you", or the stopped line. */
export function receiverCardLine(owner: string, c: ShareCard): string {
  if (cardStopped(c)) return `${owner} stopped sharing ${namesOf(c.agents)}`
  return `${owner} shared ${namesOf(c.agents.filter((a) => !a.stopped))} with you`
}

// ---- opening a card (the receiver) ----

export const askingLine = (owner: string) => `Asking ${owner}'s Mac…`

/** Whether the invite a card carries can still be used: it has a token and has not expired. */
export const cardUsable = (c: Pick<ShareCard, 'token' | 'inviteId' | 'expiresAt'>, now: number): boolean =>
  !!c.token && !!c.inviteId && (c.expiresAt === null || c.expiresAt > now)

// ---- sharing (the owner) ----

/** The host's refusal of a share to someone the owner removed. The words are the host's; the app reads them to offer the way back. */
export function removedRefusal(error: unknown): { name: string } | null {
  const e = error as { status?: number; message?: string } | null
  if (!e || e.status !== 400 || typeof e.message !== 'string') return null
  const m = /^You removed (.+)\. Undo to share again\.$/s.exec(e.message.trim())
  return m ? { name: m[1]! } : null
}

export const removedLine = (name: string) => `You removed ${name}`
export const addBackLabel = (name: string) => `Add ${name} back`

/** Signed in as <email>, until the first share. A privaterelay address says only how it was made. */
export function signedInLine(email: string | null | undefined): string | null {
  const e = email?.trim()
  if (!e) return null
  return /@privaterelay\.appleid\.com$/i.test(e) ? 'Signed in with Apple · email hidden' : `Signed in as ${e}`
}

export const randomRequestId = (): string => crypto.randomUUID()

// ---- The owner's switch for a guest's own accounts (the designer's guest-accounts spec, Kai's side) ----

export const accountsSwitchTitle = (name: string) => `Can use ${name}'s accounts`
export const ACCOUNTS_SWITCH_SUB = 'Like Google Drive, read only'
/** The privacy line under the switch, shown while it is on. Names no email: the owner never sees one. */
export const accountsPrivacyLine = (name: string, agent: string, computer: string) =>
  `${sentenceName(name)} signs in on ${name}'s own device, read only. The sign-in is kept in your Composio account; what ${agent} reads for ${name} is saved on ${computer}. ${agent} uses it in ${name}'s chats only.`
export const accountsChoseLine = (name: string, agent: string) => `${sentenceName(name)} chose it for ${agent}`
export const turnOffTitle = (agent: string, name: string) => `Stop ${agent} using ${name}'s accounts?`
export const turnOffBody = (agent: string, name: string, service: string) => `${agent} stops reading ${name}'s ${service} now. ${sentenceName(name)} stays connected and sees it's off.`
/** The agent row's second line on a person, when the switch is on for that share. */
export const agentRowLine = (level: string, name: string, accountsOn: boolean) => (accountsOn ? `${level} · ${name}'s accounts` : level)

/** "composio-googledrive" -> "Google Drive". The host sends the connector id; the app names it. */
export function serviceLabel(connector: string): string {
  if (connector === 'composio-googledrive') return 'Google Drive'
  return connector.replace(/^composio-/, '').replace(/[-_]+/g, ' ').replace(/^./, (c) => c.toUpperCase())
}
