// Profile photos by hash: one request per hash however many faces ask, the bytes checked before they are shown, object
// URLs released, and a failure remembered so nothing loops. One per account and computer; the disk is absent on the web.
import { Observable } from '../lib/observable.ts'

export const PHOTO_MAX_BYTES = 100 * 1024

export interface PhotoDisk {
  get(hash: string): Promise<Uint8Array | null>
  put(hash: string, bytes: Uint8Array): Promise<void>
  hashes(): Promise<string[]>
  remove(hash: string): Promise<void>
}

export interface PhotoDeps {
  disk: PhotoDisk | null
  createURL: (bytes: Uint8Array, type: string) => string
  revokeURL: (url: string) => void
  /** SHA-256 in lowercase hex, the host's name for a photo. */
  digest: (bytes: Uint8Array) => Promise<string>
}

/** The media type by the bytes themselves; null for anything but JPEG, PNG and WebP. */
export function sniffPhoto(b: Uint8Array): 'image/jpeg' | 'image/png' | 'image/webp' | null {
  const at = (i: number, sig: number[]) => sig.every((v, n) => b[i + n] === v)
  if (at(0, [0xff, 0xd8, 0xff])) return 'image/jpeg'
  if (at(0, [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])) return 'image/png'
  if (at(0, [0x52, 0x49, 0x46, 0x46]) && at(8, [0x57, 0x45, 0x42, 0x50])) return 'image/webp'
  return null
}

/** base64url without padding, as `roomPhoto` sends it; null when it is not that or is too big. */
export function photoBytes(data: unknown): Uint8Array | null {
  if (typeof data !== 'string' || data.length > Math.ceil(PHOTO_MAX_BYTES / 3) * 4) return null
  try {
    const raw = atob(data.replace(/-/g, '+').replace(/_/g, '/'))
    return Uint8Array.from(raw, (c) => c.charCodeAt(0))
  } catch {
    return null
  }
}

export type PhotoLoad = () => Promise<{ data: string }>

export class PhotoCache extends Observable {
  private urls = new Map<string, string>()
  /** The request on its way per hash; dropping the entry makes its answer void. */
  private pending = new Map<string, symbol>()
  private failed = new Set<string>()

  constructor(private deps: PhotoDeps) {
    super()
  }

  /** The URL to draw, else null (the drawn face). `load` is null when the host can't be asked now. */
  url(hash: string, load: PhotoLoad | null): string | null {
    const held = this.urls.get(hash)
    if (held) return held
    if (!this.pending.has(hash) && !this.failed.has(hash)) void this.fetch(hash, load)
    return null
  }

  private async checked(hash: string, bytes: Uint8Array | null) {
    if (!bytes || bytes.length > PHOTO_MAX_BYTES) return null
    const type = sniffPhoto(bytes)
    // Bytes that aren't what the hash names are a newer or an older photo.
    return type && (await this.deps.digest(bytes)) === hash ? { bytes, type } : null
  }

  private async fetch(hash: string, load: PhotoLoad | null) {
    const mine = Symbol()
    this.pending.set(hash, mine)
    const wanted = () => this.pending.get(hash) === mine
    let photo: Awaited<ReturnType<PhotoCache['checked']>> = null
    let kept = false
    try {
      photo = await this.checked(hash, (await this.deps.disk?.get(hash).catch(() => null)) ?? null)
      kept = !!photo
      if (!photo && load && wanted()) photo = await this.checked(hash, photoBytes((await load()).data))
    } catch {
      // Refused or unreachable: the drawn face.
    }
    if (!wanted()) return
    this.pending.delete(hash)
    if (!photo) {
      // Offline with nothing on disk is not a failure: ask once the host can be.
      if (load) this.failed.add(hash)
      return
    }
    this.urls.set(hash, this.deps.createURL(photo.bytes, photo.type))
    if (!kept) void this.deps.disk?.put(hash, photo.bytes).catch(() => {})
    this.changed()
  }

  /** Lets failed hashes be asked again: after a resync or a reconnect. */
  retry() {
    if (!this.failed.size) return
    this.failed.clear()
    this.changed()
  }

  private forget(hash: string) {
    const url = this.urls.get(hash)
    if (url) this.deps.revokeURL(url)
    this.urls.delete(hash)
    this.pending.delete(hash)
    this.failed.delete(hash)
  }

  /** Deletes every photo no member list names. */
  async keep(named: ReadonlySet<string>) {
    const seen = [...this.urls.keys(), ...this.pending.keys(), ...this.failed]
    for (const hash of seen) if (!named.has(hash)) this.forget(hash)
    for (const hash of (await this.deps.disk?.hashes().catch(() => [])) ?? []) {
      if (!named.has(hash)) await this.deps.disk!.remove(hash).catch(() => {})
    }
    this.changed()
  }

  /** Releases the URLs and voids what is on its way; the disk stays for the next time. */
  release() {
    for (const hash of [...this.urls.keys(), ...this.pending.keys()]) this.forget(hash)
    this.failed.clear()
  }
}
