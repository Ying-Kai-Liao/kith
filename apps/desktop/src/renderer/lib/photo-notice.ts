// "Everyone in your groups now sees your photo": whether a group shows the reader's own photo, where the line sits, and
// the once-per-account memory's shared parts. Pure, so each condition is tested alone.
import type { MyRoom } from '../../shared/host-contract.gen.ts'

/** `localStorage` key prefix: this account was told its photo shows, by the line or by the name step. */
export const PHOTO_TOLD = 'kith.photoTold.'

/** `unknown` is a list that isn't a live answer yet: nothing may start on it, and a line already up stays. */
export type PhotoHere = 'yes' | 'no' | 'unknown'

export interface PhotoFacts {
  /** The account has a picture of its own. */
  hasPhoto: boolean
  online: boolean
  /** An invited person's own view of the group (`myRooms`); absent for the owner. */
  room: Pick<MyRoom, 'members'> | undefined
  /** `room` is from the host, not from the mirror. */
  roomsLive: boolean
  /** The owner's two live reads; null until both have answered. `ownerPhoto` is absent on a host before photos. */
  owner: { ownerPhoto: string | null; others: boolean } | null
  isOwner: boolean
}

export function photoHere({ hasPhoto, online, room, roomsLive, owner, isOwner }: PhotoFacts): PhotoHere {
  if (!hasPhoto) return 'no'
  if (!online) return 'unknown'
  if (!isOwner) {
    if (!roomsLive) return 'unknown'
    return room?.members?.some((m) => m.you && !!m.photo) ? 'yes' : 'no'
  }
  if (!owner) return 'unknown'
  return owner.ownerPhoto && owner.others ? 'yes' : 'no'
}

/**
 * The row the line goes before: the first one newer than `after`, the newest time it was counted under. Null (not counted
 * yet) keeps it at the end. A topic's title stays with the row under it.
 */
export function noticeIndex(items: readonly { kind: string; date?: number; entry?: { createdAt: number }; root?: { createdAt: number } }[], after: number | null): number {
  if (after === null) return items.length
  let at = items.findIndex((i) => (i.date ?? i.entry?.createdAt ?? i.root?.createdAt ?? -Infinity) > after)
  if (at < 0) return items.length
  while (at > 0 && items[at - 1]!.kind === 'topicDivider') at--
  return at
}

type Locks = Pick<LockManager, 'request'>

/** Claims made in this window, for a browser without Web Locks. */
const claimed = new Set<string>()

/**
 * One holder of `name` at a time, across the windows and tabs of this device; closing a window lets go. Resolves to the
 * release, or null while someone else holds it.
 */
export function claim(name: string, locks: Locks | null | undefined = globalThis.navigator?.locks): Promise<(() => void) | null> {
  if (!locks) {
    if (claimed.has(name)) return Promise.resolve(null)
    claimed.add(name)
    return Promise.resolve(() => void claimed.delete(name))
  }
  return new Promise((done) => {
    locks
      .request(name, { ifAvailable: true }, (lock) => {
        if (!lock) return done(null)
        return new Promise<void>((release) => done(release))
      })
      .catch(() => done(null))
  })
}

/** The web's sign-out wipe, keeping who was told: an account id and a flag, no chat content. */
export function clearKeepingTold(storage: Storage) {
  const told = Array.from({ length: storage.length }, (_, i) => storage.key(i)).filter((k): k is string => !!k && k.startsWith(PHOTO_TOLD))
  storage.clear()
  for (const key of told) storage.setItem(key, '1')
}
