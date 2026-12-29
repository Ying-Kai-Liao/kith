// Is a user entry another person's post in the chat, and what are they called? One answer for the chat, its grouping,
// a topic's room and a topic card, so they can't disagree about whose side a message is on. Pure.
import type { Entry } from '../../../shared/models.ts'
import { isOwnMessage } from '../../../shared/room-unsend.ts'
import { classifyPrompt } from './others-run.ts'

/** Who is looking: `member` is an invited person in their room, `owner` the computer's owner. */
export interface Viewer {
  member: boolean
  owner: boolean
}

export const OWNER_VIEW: Viewer = { member: false, owner: true }

export const viewerOf = (store: { myRooms: { has(id: string): boolean }; isOwner: boolean }, botId: string): Viewer =>
  ({ member: store.myRooms.has(botId), owner: store.isOwner })

/** Another person's post. `person` is null for the owner as an invited person sees them: the host sends no sender. */
export interface PersonPost {
  person: string | null
}

export function personPost(e: Entry, viewer: Viewer): PersonPost | null {
  // An invited person outside a room is in a chat of their own: everything a person wrote there is theirs.
  if (e.kind !== 'user' || (!viewer.member && !viewer.owner)) return null
  if (e.data.sender?.botId || isOwnMessage(e, viewer.member)) return null
  if (e.data.sender?.person) return { person: e.data.sender.person }
  // The host strips `prompter` for an invited person, so what is neither theirs nor another person's is the owner's.
  return viewer.member && classifyPrompt(e).by !== 'other' ? { person: null } : null
}

/** The message an unanswered line answers: the newest of the viewer's own above it (the host names none). */
export function answeredBy(above: Entry[], member: boolean): Entry | undefined {
  return [...above].reverse().find((e) => e.kind === 'user' && isOwnMessage(e, member) && !e.data.hiddenFrom?.length && e.data.status !== 'cancelled')
}

export interface PersonNames {
  /** The name the store has for a person, if any. */
  known: (person: string) => string | undefined
  owner: string
}

export const UNNAMED_PERSON = 'A guest'

/** What to call a person, never by their id: the host sends the id as the name when it has none. */
export function personName(person: string | null, sent: string | undefined, names: PersonNames): string {
  if (person === null) return names.owner
  for (const name of [sent, names.known(person)]) {
    const said = name?.trim()
    if (said && said !== person) return said
  }
  return UNNAMED_PERSON
}
