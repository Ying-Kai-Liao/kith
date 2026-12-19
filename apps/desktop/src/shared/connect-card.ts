// The Connect card: a permission entry whose `data.card` is "connect" (host `cards/connect.rs`). An agent run that found an
// app not connected asked for it; the owner connects it with one tap. The host decides the plan from state:
//   grant   the owner already has the app, the agent doesn't: the button answers the card (`connect`), no sign-in
//   signin  not connected or signed out: connectStart -> a page to open (or fields), then connectCheck settles
// An entry without `data.connect` (an older host) is the plain permission card.

import type { Entry } from './models.ts'

export interface ConnectRequest {
  /** The connector id. */
  service: string
  /** The app's name as the owner reads it. */
  title: string
  logo: string | null
  kind: 'composio' | 'native'
  plan: 'grant' | 'signin'
  agent: string
  why: string
  /** The owner's account of the app, as the apps label it. */
  account: string | null
  /** The host's word: pending, connected, voided, denied, expired. */
  state: string
}

/** How the card is drawn: what the owner sees now. */
export type ConnectPhase = 'waiting' | 'connecting' | 'fields' | 'connected' | 'failed' | 'declined'

/** What the owner's own taps added on top of the host's state; never kept past the entry settling. */
export interface ConnectLocal {
  /** The sign-in page is open and the card is waiting for it. */
  connecting: boolean
  /** The fields form of a key app is open. */
  fields: boolean
  /** The last try failed: the host was away, or it said no. */
  failed: 'offline' | 'general' | null
}

export const IDLE: ConnectLocal = { connecting: false, fields: false, failed: null }

/** The sign-in poll: every few seconds, bounded like the Extensions Composio poll (10 minutes). */
export const POLL_MS = 2000
export const POLL_TRIES = 300

const str = (v: unknown) => (typeof v === 'string' && v.trim() ? v : null)

export function connectOf(e: Pick<Entry, 'kind' | 'data'>): ConnectRequest | null {
  if (e.kind !== 'permission' || e.data.card !== 'connect') return null
  const c = e.data.connect as Partial<Record<keyof ConnectRequest, unknown>> | undefined
  const service = str(c?.service)
  const title = str(c?.title)
  if (!c || !service || !title) return null
  return {
    service,
    title,
    logo: str(c.logo),
    kind: c.kind === 'native' ? 'native' : 'composio',
    // A plan this version doesn't know is the safe one: the sign-in asks for nothing the owner didn't see.
    plan: c.plan === 'grant' ? 'grant' : 'signin',
    agent: str(c.agent) ?? 'The agent',
    why: typeof c.why === 'string' ? c.why : '',
    account: str(c.account),
    state: str(c.state) ?? 'pending',
  }
}

export const isConnectCard = (e: Pick<Entry, 'kind' | 'data'>) => connectOf(e) !== null

/** Where the card stands: the host's word first (another device may have settled it), then what this device is doing. */
export function connectPhase(e: Pick<Entry, 'kind' | 'data'>, local: ConnectLocal): ConnectPhase {
  const c = connectOf(e)
  if (c?.state === 'connected') return 'connected'
  if (c && c.state !== 'pending') return 'declined'
  if (e.data.status && e.data.status !== 'pending') return e.data.selected === 'connect' ? 'connected' : 'declined'
  if (local.failed) return 'failed'
  if (local.fields) return 'fields'
  return local.connecting ? 'connecting' : 'waiting'
}

export const connectTitle = (c: ConnectRequest, agent: string) => (c.plan === 'grant' ? `Give ${agent} access to ${c.title}` : `Connect ${c.title}`)
export const connectButton = (c: ConnectRequest, phase: ConnectPhase) => (phase === 'failed' ? 'Try again' : c.plan === 'grant' ? 'Give access' : 'Connect')
export const connectCaption = (c: ConnectRequest, agent: string) => [`Only ${agent} gets this connection.`, c.account ? `Account: ${c.account}` : null].filter(Boolean).join(' ')

/** The red footnote of a failed try; the computer's name when it is known and was the trouble. */
export function connectFailure(c: ConnectRequest, failed: 'offline' | 'general', computer: string | null): string {
  if (failed === 'offline') return computer ? `${computer} is offline. Try again when it's back.` : "The computer is offline. Try again when it's back."
  return `Couldn't connect ${c.title}. Nothing changed.`
}

/** What the fields form of a key app sends: only the filled ones. */
export const filledFields = (values: Record<string, string>) => Object.fromEntries(Object.entries(values).filter(([, v]) => v !== ''))
