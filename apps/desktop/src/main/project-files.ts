// Opens a project's files from Work and the project page. The renderer names a file only as (project, id): for this
// Mac's own file the path comes from asking this Mac's host here, so no window can open a path it chooses, and a path
// another computer sent never reaches this. Another computer's file arrives as bytes, into one folder the app owns.
// What may open and what is only shown in Finder is shared/open-rule.ts.
import { createHash, randomUUID } from 'node:crypto'
import { lstat, mkdir, open, readdir, rename, rm, stat, type FileHandle } from 'node:fs/promises'
import { isAbsolute, join } from 'node:path'
import { FILE_CHUNK_SIZE, FILE_LIMIT } from '../shared/files.ts'
import type { FetchedFile, OpenedFile } from '../shared/ipc'
import { fetchedName, GONE_WORDS, openRule } from '../shared/open-rule.ts'

const GONE = GONE_WORDS
const FAILED = "Couldn't open it"
/** Fetched copies older than this are removed, and the oldest beyond this many bytes. */
const KEEP_MS = 3 * 86_400_000
const KEEP_BYTES = 1_000_000_000
const STALE_PARTIAL_MS = 3_600_000

export interface ProjectFileDeps {
  /** A call to this Mac's own host. */
  host: <T>(method: string, params: object) => Promise<T>
  /** The folder of fetched copies; only this module writes in it. */
  folder: string
  shell: { openPath: (path: string) => Promise<string>; showItemInFolder: (path: string) => void }
}

interface Fetch {
  owner: number
  file: FileHandle
  dir: string
  partial: string
  destination: string
  size: number
  offset: number
}

const exists = (path: string) => lstat(path).then(() => true, () => false)

/** A Finder alias is a bookmark: `book`, four bytes, `mark`. */
async function isAlias(path: string) {
  const file = await open(path, 'r')
  try {
    const head = Buffer.alloc(16)
    await file.read(head, 0, 16, 0)
    return head.toString('latin1', 0, 4) === 'book' && head.toString('latin1', 8, 12) === 'mark'
  } finally {
    await file.close()
  }
}

export function projectFiles({ host, folder, shell }: ProjectFileDeps) {
  const fetches = new Map<string, Fetch>()

  /** Opens or shows a path this module vouches for; a link, or anything that is no file or folder, is refused. */
  async function show(path: string, name: string): Promise<OpenedFile> {
    const meta = await lstat(path).catch(() => null)
    if (!meta || (!meta.isFile() && !meta.isDirectory())) return { error: GONE }
    const rule = openRule({
      name,
      folder: meta.isDirectory(),
      executable: meta.isFile() && (meta.mode & 0o111) !== 0,
      alias: meta.isFile() && (await isAlias(path).catch(() => true)),
      bundled: meta.isDirectory() && ((await exists(join(path, 'Contents'))) || (await exists(join(path, 'Info.plist')))),
    })
    // No app for it: Finder can still show where it is.
    if (rule === 'reveal' || (await shell.openPath(path))) shell.showItemInFolder(path)
    return { error: null }
  }

  async function openLocal(project: string, id: string): Promise<OpenedFile> {
    if (typeof project !== 'string' || typeof id !== 'string') return { error: FAILED }
    let found: { name?: unknown; path?: unknown } | undefined
    try {
      const answer = await host<{ projects: { project: { id: string }; files: { id: string; name: string; path?: string }[] }[] }>('projectFiles', { project })
      found = answer.projects.find((p) => p.project.id === project)?.files.find((f) => f.id === id)
    } catch {
      return { error: FAILED }
    }
    const { path, name } = found ?? {}
    if (typeof path !== 'string' || typeof name !== 'string' || !isAbsolute(path)) return { error: GONE }
    return show(path, name)
  }

  /** Removes old copies; the folders in use stay. */
  async function clean(now = Date.now()) {
    const busy = new Set([...fetches.values()].map((f) => f.dir))
    const kept: { dir: string; at: number; size: number }[] = []
    for (const entry of await readdir(folder).catch(() => [])) {
      const dir = join(folder, entry)
      if (busy.has(dir)) continue
      const at = (await lstat(dir).catch(() => null))?.mtimeMs ?? 0
      let size = 0
      for (const name of await readdir(dir).catch(() => [])) {
        const file = await stat(join(dir, name)).catch(() => null)
        // A partial nobody has written to for an hour was left by a quit or a crash.
        if (file && name.endsWith('.kith-partial') && now - file.mtimeMs > STALE_PARTIAL_MS) await rm(join(dir, name), { force: true })
        else size += file?.size ?? 0
      }
      if (now - at > KEEP_MS) await rm(dir, { recursive: true, force: true })
      else kept.push({ dir, at, size })
    }
    let total = kept.reduce((n, k) => n + k.size, 0)
    for (const k of kept.sort((a, b) => a.at - b.at)) {
      if (total <= KEEP_BYTES) break
      await rm(k.dir, { recursive: true, force: true })
      total -= k.size
    }
  }

  async function begin(owner: number, meta: FetchedFile): Promise<string> {
    const { computerId, project, id, name, size } = meta
    if ([computerId, project, id, name].some((v) => typeof v !== 'string') || !Number.isSafeInteger(size) || size < 0 || size > FILE_LIMIT) throw new Error('Invalid file')
    await clean().catch(console.error)
    // The folder's name is our own, so nothing another computer says is ever part of a path but the last name.
    const dir = join(folder, createHash('sha256').update(JSON.stringify([computerId, project, id])).digest('hex').slice(0, 24))
    await mkdir(dir, { recursive: true, mode: 0o700 })
    const handle = randomUUID()
    const partial = join(dir, `.${handle}.kith-partial`)
    const file = await open(partial, 'wx', 0o600)
    fetches.set(handle, { owner, file, dir, partial, destination: join(dir, fetchedName(name)), size, offset: 0 })
    return handle
  }

  function owned(owner: number, handle: string) {
    const fetch = fetches.get(handle)
    if (!fetch || fetch.owner !== owner) throw new Error('Unknown download')
    return fetch
  }

  async function drop(handle: string, fetch: Fetch) {
    fetches.delete(handle)
    await fetch.file.close().catch(() => {})
    await rm(fetch.partial, { force: true })
  }

  async function write(owner: number, handle: string, offset: number, data: Uint8Array) {
    const fetch = owned(owner, handle)
    if (offset !== fetch.offset || !data.length || data.length > FILE_CHUNK_SIZE || offset + data.length > fetch.size) throw new Error('Invalid file chunk')
    fetch.offset += data.length
    await fetch.file.write(data, 0, data.length, offset)
  }

  async function finish(owner: number, handle: string): Promise<OpenedFile> {
    const fetch = owned(owner, handle)
    if (fetch.offset !== fetch.size) throw new Error('Download was truncated or changed')
    await fetch.file.close()
    await rename(fetch.partial, fetch.destination)
    fetches.delete(handle)
    return show(fetch.destination, fetch.destination.slice(fetch.dir.length + 1))
  }

  async function cancel(owner: number, handle: string) {
    const fetch = fetches.get(handle)
    if (fetch && fetch.owner === owner) await drop(handle, fetch)
  }

  /** A window went away: its fetches go with it. */
  async function forget(owner: number) {
    for (const [handle, fetch] of fetches) if (fetch.owner === owner) await drop(handle, fetch)
  }

  return { openLocal, begin, write, finish, cancel, forget, clean }
}
