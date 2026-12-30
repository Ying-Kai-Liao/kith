// The faces of one computer's group rooms: who has which photo (`myRooms`, or `people` plus `roomPeople`), the bytes
// (`roomPhoto`, cached by hash per account and computer), and the delete when no member list names a hash any more.
// On the web nothing is written to the device: photos live as long as the page.
import { Observable, useModel } from '../lib/observable'
import { EMPTY_INDEX, memberFace, memberSweep, ownerFace, ownerHashes, type FaceIndex, type FaceRef } from '../lib/room-faces'
import { account } from './account'
import type { BotStore } from './bot-store'
import { peopleFor } from './people-store'
import { PhotoCache } from './photo-cache'
import { dropPhotos, photoDisk } from './photo-disk'
import { roomPeopleFor } from './room-people-store'

const accountKey = () => account.user?.userId ?? 'local'

const sha256 = async (bytes: Uint8Array) =>
  [...new Uint8Array(await crypto.subtle.digest('SHA-256', bytes as BufferSource))].map((b) => b.toString(16).padStart(2, '0')).join('')

// An account that was signed in here and no longer is takes its photos with it.
let held = new Set<string>()
account.subscribe(() => {
  if (!account.isReady) return
  const now = new Set([...(account.user ? [account.user.userId] : []), ...account.accounts.map((a) => a.userId)])
  const left = [...held].filter((id) => !now.has(id))
  held = now
  if (left.length) void dropPhotos((a) => left.includes(a))
})

export class RoomFaces extends Observable {
  private index: FaceIndex = EMPTY_INDEX
  private cache!: PhotoCache
  private disk: ReturnType<typeof photoDisk> | null = null
  private owner = ''
  /** The hashes of the last sweep; null before the first, so an empty list sweeps too. */
  private named: string | null = null
  private watched = new Set<string>()
  /** Keeps the public hook's version moving when the cache has something new. */
  private unwatchCache: (() => void) | null = null

  constructor(private store: BotStore) {
    super()
    this.reopen()
    account.subscribe(() => accountKey() !== this.owner && this.reopen())
    let online = store.connection.kind === 'online'
    store.subscribe(() => {
      // The computer was left or removed: its disk is emptied by `dropData`, the URLs here.
      if (store.dropped) return this.cache.release()
      const was = online
      online = store.connection.kind === 'online'
      if (online && !was) this.cache.retry()
      this.noteRooms()
    })
    const people = peopleFor(store)
    people.subscribe(() => this.notePeople())
    // A batch of photos arriving, changing or going is announced as a resync.
    store.resyncListeners.add(() => {
      this.cache.retry()
      if (!store.isOwner) return
      void people.load()
      for (const room of this.watched) void roomPeopleFor(store, room).load()
    })
  }

  /** Another account never sees the last one's photos: a new cache, and nothing carried over. */
  private reopen() {
    this.owner = accountKey()
    this.unwatchCache?.()
    this.cache?.release()
    this.disk = window.kith.platform === 'web' ? null : photoDisk(this.owner, this.store.computer.id)
    this.cache = new PhotoCache({
      disk: this.disk,
      createURL: (bytes, type) => URL.createObjectURL(new Blob([bytes as BlobPart], { type })),
      revokeURL: (url) => URL.revokeObjectURL(url),
      digest: sha256,
    })
    this.unwatchCache = this.cache.subscribe(() => this.changed())
    this.index = EMPTY_INDEX
    this.named = null
    const mine = this.owner
    void this.disk
      ?.index<FaceIndex>()
      .then((kept) => {
        // Only until the host has answered.
        if (!kept || mine !== this.owner || this.index !== EMPTY_INDEX) return
        this.index = kept
        this.changed()
      })
      .catch(() => {})
    this.changed()
  }

  private sweep(named: Set<string>) {
    const next = [...named].sort().join()
    if (next === this.named) return
    this.named = next
    void this.cache.keep(named)
  }

  private noteRooms() {
    const named = this.store.isOwner ? null : memberSweep(this.store)
    if (named) this.sweep(named)
  }

  private notePeople() {
    const people = peopleFor(this.store)
    if (!this.store.isOwner || people.supported !== true) return
    this.save({
      ...this.index,
      ownerPhoto: people.ownerPhoto,
      ownerSky: people.ownerSky,
      people: people.people.map((p) => ({ personId: p.personId, key: p.key ?? null, photo: p.photo ?? null, sky: p.sky ?? null })),
    })
    this.sweep(ownerHashes(this.index))
  }

  private save(index: FaceIndex) {
    if (JSON.stringify(index) === JSON.stringify(this.index)) return
    this.index = index
    void this.disk?.setIndex(index).catch(() => {})
    this.changed()
  }

  /** The owner's read of who sits in a group. */
  load(room: string) {
    if (!this.store.isOwner || this.store.connection.kind !== 'online') return
    const model = roomPeopleFor(this.store, room)
    if (!this.watched.has(room)) {
      this.watched.add(room)
      model.subscribe(() => {
        if (model.enabled === null) return
        this.save({ ...this.index, rooms: { ...this.index.rooms, [room]: model.stays.filter((s) => (s.leftGen ?? null) === null).map((s) => s.person) } })
      })
    }
    void model.load()
    const people = peopleFor(this.store)
    if (people.supported === null) void people.load()
  }

  /** The person ids with an open stay in a group, as the owner last read them. */
  seated(room: string): string[] {
    return this.index.rooms[room] ?? []
  }

  /** `person` is what a line or message names them by here; null for the owner. */
  face(room: string, person: string | null, sent?: number): FaceRef {
    const mine = this.store.myRooms.get(room)
    return mine ? memberFace(mine, person, sent) : ownerFace(this.index, room, person, sent)
  }

  /** The URL of their photo, or null to draw the face. */
  photo(room: string, ref: FaceRef): string | null {
    if (!ref.photo) return null
    const client = this.store.connection.kind === 'online' ? this.store.client : null
    return this.cache.url(ref.photo, client ? () => client.callHost('roomPhoto', ref.key ? { room, key: ref.key } : { room }) : null)
  }
}

const models = new WeakMap<BotStore, RoomFaces>()

export function roomFacesFor(store: BotStore): RoomFaces {
  let model = models.get(store)
  if (!model) models.set(store, (model = new RoomFaces(store)))
  return model
}

export const useRoomFaces = (store: BotStore) => useModel(roomFacesFor(store))
