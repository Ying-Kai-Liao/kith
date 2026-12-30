// Is a user entry another person's post in the chat, and what are they called? One answer for the chat, its grouping,
// a topic's room and a topic card, so they can't disagree about whose side a message is on. Pure.
import type { Entry } from '../../../shared/models.ts'
import { isOwnMessage } from '../../../shared/room-unsend.ts'
import type { ChatItem } from './flat-chat.ts'
import { classifyPrompt, promptedBy } from './others-run.ts'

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

/** Did the viewer write this? Not another person, an outside bot, or anything that prompted for someone else. */
export function isViewersPost(e: Entry, viewer: Viewer): boolean {
  return e.kind === 'user' && !e.data.sender?.botId && !personPost(e, viewer) && promptedBy(e) !== 'other'
}

/**
 * The newest row's id when the viewer wrote it, else null: a new one brings a reader of history back to the bottom, and
 * no one else's line does. It is the row's id, so the host's copy of a sent message doesn't pull them down a second time.
 */
export function ownNewestId(newest: ChatItem | undefined, viewer: Viewer): string | null {
  return newest?.kind === 'entry' && isViewersPost(newest.entry, viewer) ? newest.id : null
}

/** The message an unanswered line answers: the newest of the viewer's own above it (the host names none). */
export function answeredBy(above: Entry[], member: boolean): Entry | undefined {
  return [...above].reverse().find((e) => e.kind === 'user' && isOwnMessage(e, member) && !e.data.hiddenFrom?.length && e.data.status !== 'cancelled')
}
