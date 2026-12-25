// Taking back a sent message in a group room (host contract `unsend`): the author may for a short while, and the row then
// becomes a tombstone for everyone. Pure; the host stays the judge, so a refusal is shown, never second-guessed.

/** Seconds after a message was written that its author can still unsend it in a group room (contract `unsend`: createdAt + 600 s). */
export const ROOM_UNSEND_WINDOW_SECS = 600

/** What the unsent row says in place of the message (sidebar and home previews use it too). */
export const UNSENT_TEXT = 'Message unsent'

/** What a viewer's rules read off a message. */
export interface UnsendFacts {
  kind: string
  createdAt: number
  data: {
    status?: string
    clientNonce?: string
    sender?: { person?: string; botId?: string } | null
    prompter?: { kind: string } | null
  }
}

/** Where the viewer sees the message from. `room`: a group room; `member`: an invited person still seated in it. */
export interface UnsendView {
  room: boolean
  member: boolean
  now: number
}

/** A user message the author took back: the host keeps the row with no text, attachments, pasted or reactions. */
export const isUnsent = (e: { data: { status?: string } }): boolean => e.data.status === 'unsent'

/** True while the message is inside the window. */
export const inUnsendWindow = (createdAt: number, now: number): boolean => now < createdAt + ROOM_UNSEND_WINDOW_SECS * 1000

/** Whether the viewer wrote this message: the owner's carries no sender; a person sees their own `clientNonce` and no one else's. */
export function isOwnMessage(e: UnsendFacts, member: boolean): boolean {
  if (member) return !!e.data.clientNonce && !e.data.sender?.botId
  if (e.data.sender?.person || e.data.sender?.botId) return false
  const by = e.data.prompter?.kind
  return !by || by === 'app' || by === 'terminal'
}

/**
 * Whether Unsend shows on a message. A queued message waits to be taken back at any age (1:1 only: a room post is sent at
 * once). In a room it is the author's own sent message, inside the window.
 */
export function canUnsend(e: UnsendFacts, view: UnsendView): boolean {
  if (e.kind !== 'user') return false
  if (!view.room) return e.data.status === 'queued'
  if (e.data.status !== 'sent' || !isOwnMessage(e, view.member)) return false
  return inUnsendWindow(e.createdAt, view.now)
}
