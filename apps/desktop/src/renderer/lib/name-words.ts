// The words of the name step, and whether it may offer a photo: only with a group named, whose cloud and computer both
// show photos (`photos` on the invite's preview or the room; absent means not known). Pure.
import type { InvitePreviewContent } from '../../shared/invite-preview.ts'
import { ownerName } from '../../shared/person-name.ts'

/** Who and where the dialog speaks of; either may be unknown. */
export interface NamePlace {
  owner: string | null
  room: string | null
  /** Never true without a room: photos show only in groups. */
  photos: boolean
}

// TODO: read the field itself once the contract carries it.
export const photosOn = (from: object | null | undefined): boolean => (from as { photos?: unknown } | null | undefined)?.photos === true

const place = (owner: string | null, room: string | null, from: object | null | undefined): NamePlace => ({ owner, room, photos: room !== null && photosOn(from) })

/** From the opened invite; none, or one still loading, names nobody and offers no photo. */
export const invitePlace = (preview: InvitePreviewContent | null): NamePlace =>
  place(ownerName(preview?.ownerName), preview?.items.find((i) => i.kind === 'group')?.name ?? null, preview)

/** For someone already in: one room gives the name, the owner and the flag. */
export const roomPlace = (room: { name: string; ownerName?: string | null } | undefined): NamePlace =>
  place(ownerName(room?.ownerName), room?.name ?? null, room)

export function seenByLine({ owner, room, photos }: NamePlace): string {
  if (room) return `Everyone in ${room} sees your name${photos ? ' and photo' : ''}.`
  return owner ? `${owner} sees your name.` : 'The people you chat with see your name.'
}
