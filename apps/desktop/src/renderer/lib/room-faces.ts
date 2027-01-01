// Which face belongs to whom in a group room, for both viewers: an invited person knows people by their room key
// (`myRooms` members), the owner by person id (`people`, joined to the room by `roomPeople`). Pure.
import type { MyRoom } from '@shared/host-contract.gen'
import { OWNER_SEED } from '../components/kith/person-face.ts'

/** What the owner's app knows of faces. Kept on the Mac beside the photos, so they show offline. */
export interface FaceIndex {
  ownerPhoto: string | null
  ownerSky?: number | null
  people: { personId: string; key: string | null; photo: string | null; sky?: number | null }[]
  /** The people with an open stay, per group. A group absent here has not been read. */
  rooms: Record<string, string[]>
}

export const EMPTY_INDEX: FaceIndex = { ownerPhoto: null, people: [], rooms: {} }

export interface FaceRef {
  /** Picks the drawn sky when the host sent no number. */
  seed: string
  sky?: number | null
  /** The photo to show, null for none. */
  photo: string | null
  /** What `roomPhoto` takes for them; null for the owner. */
  key: string | null
}

/** An invited person's view: `person` is a member key, null for the owner. `sent` is the message's own `sender.sky`, for someone who left. */
export function memberFace(room: Pick<MyRoom, 'members'>, person: string | null, sent?: number): FaceRef {
  const m = room.members?.find((x) => (person === null ? x.owner : x.key === person))
  return { seed: person ?? OWNER_SEED, sky: m?.sky ?? sent, photo: m?.photo ?? null, key: person }
}

/** The owner's view: `person` is a person id (or key), null for the owner themself. */
export function ownerFace(index: FaceIndex, room: string, person: string | null, sent?: number): FaceRef {
  if (person === null) return { seed: OWNER_SEED, sky: index.ownerSky ?? sent, photo: index.ownerPhoto, key: null }
  const row = index.people.find((p) => p.personId === person || p.key === person)
  // Someone who left or was removed keeps their sky, not their photo.
  const seated = !!row && !!index.rooms[room]?.includes(row.personId)
  return { seed: row?.key ?? person, sky: row?.sky ?? sent, photo: seated && row.key ? row.photo : null, key: row?.key ?? null }
}

/** The hashes an invited person's rooms still name, or null while their rooms haven't been read: nothing is known then. */
export function memberSweep(store: { myRooms: ReadonlyMap<string, Pick<MyRoom, 'members'>>; closedRooms: ReadonlySet<string>; myRoomsRead: boolean }): Set<string> | null {
  if (!store.myRoomsRead && !store.myRooms.size && !store.closedRooms.size) return null
  return memberHashes(store.myRooms.values())
}

/** Every hash a member list still names; a cached photo outside this set goes. */
export function memberHashes(rooms: Iterable<Pick<MyRoom, 'members'>>): Set<string> {
  const out = new Set<string>()
  for (const r of rooms) for (const m of r.members ?? []) if (m.photo) out.add(m.photo)
  return out
}

export function ownerHashes(index: FaceIndex): Set<string> {
  const out = new Set(index.people.flatMap((p) => (p.photo ? [p.photo] : [])))
  if (index.ownerPhoto) out.add(index.ownerPhoto)
  return out
}
