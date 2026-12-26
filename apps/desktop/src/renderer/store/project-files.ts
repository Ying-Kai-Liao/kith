import type { KithBridge } from '../../shared/ipc'
import type { ProjectFiles as ProjectFilesAnswer, Received } from '../../shared/host-contract.gen.ts'
import { decodeFileChunk, FILE_LIMIT } from '../../shared/files.ts'
import { isUnsupportedHost } from '../../shared/kith-info.ts'
import { GONE_WORDS } from '../../shared/open-rule.ts'
import type { HostClient } from '../client/host-client'
import { fileKey, LINE_FILES, type HostFile } from '../views/project/files.ts'

type Answer = Received<ProjectFilesAnswer>

/** A project's files as one computer last gave them. */
export interface Kept {
  files: HostFile[]
  total: number
  /** When the first and the latest good read of it came back. */
  firstAt: number
  readAt: number
  /** The computer's count of good reads when this first came (Work holds back a late line until the next). */
  firstRead: number
}

/** Where a click on a file stands. `here` is this Mac's own computer: nothing is fetched and no ring shows. */
export type Opening =
  | { kind: 'getting'; here: boolean; at: number }
  /** `message` is the host's or this Mac's own words; null when there are none to show. `refused`: trying again can't help. */
  | { kind: 'failed'; here: boolean; at: number; message: string | null; refused: boolean }

/** The host's answer for a project it doesn't have: that computer holds none of its files. */
const NO_PROJECT = /no project with that id/i

/**
 * The owner's project files on one computer: what `projectFiles` last listed, for Work (three a project) and for a
 * project's page (all of it), and the files being opened from it. Owner only; a host without the method has no files
 * and no error.
 */
export class ProjectFiles {
  /** By project id, from Work's read. */
  recent = new Map<string, Kept>()
  /** By project id, from the project page's read. */
  full = new Map<string, Kept>()
  /** Work's latest read didn't come back; `recent` stays. */
  recentFailed = false
  /** The projects whose page read didn't come back the latest time; `full` stays. */
  readonly fullFailed = new Set<string>()
  /** Good Work reads so far. */
  reads = 0
  private readonly openings = new Map<string, Opening>()
  /** The last read started and the last landed, per read ("" is Work's): an older answer never lands over a newer. */
  private readonly started = new Map<string, number>()
  private readonly landed = new Map<string, number>()
  private retired = false

  private readonly changed: () => void
  private readonly link: <T>(op: (c: HostClient) => Promise<T>) => Promise<T>
  private readonly computerId: string
  private readonly bridge: () => KithBridge['projectFiles']

  constructor(computerId: string, changed: () => void, link: <T>(op: (c: HostClient) => Promise<T>) => Promise<T>, bridge = () => window.kith.projectFiles) {
    this.computerId = computerId
    this.changed = changed
    this.link = link
    this.bridge = bridge
  }

  /** Stops the fetches: a retired computer's file is never opened afterwards. */
  retire() {
    this.retired = true
    this.openings.clear()
  }

  private async read(key: string, project: string | null, apply: (answer: Answer | null, old: boolean) => void) {
    const n = (this.started.get(key) ?? 0) + 1
    this.started.set(key, n)
    let answer: Answer | null = null
    let old = false
    try {
      answer = await this.link((c) => c.projectFiles(project === null ? { limit: LINE_FILES } : { project }))
    } catch (error) {
      old = isUnsupportedHost(error)
      if (!old && project !== null && NO_PROJECT.test(error instanceof Error ? error.message : '')) answer = { projects: [] }
    }
    if (n < (this.landed.get(key) ?? 0)) return
    this.landed.set(key, n)
    apply(answer, old)
  }

  private keep(from: Kept | undefined, list: Answer['projects'][number], now: number): Kept {
    return { files: list.files, total: list.total, firstAt: from?.firstAt ?? now, firstRead: from?.firstRead ?? this.reads, readAt: now }
  }

  /** Work's read: the newest files of every project. */
  loadRecent() {
    return this.read('', null, (answer, old) => {
      if (!answer) {
        if (old) this.recent.clear()
        // Only a change is announced, as in WorkProjects: a silent computer doesn't redraw the app every 30 s.
        if (this.recentFailed === !old) return
        this.recentFailed = !old
        return this.changed()
      }
      this.reads++
      const now = Date.now()
      this.recent = new Map(answer.projects.filter((p) => p.files.length).map((p) => [p.project.id, this.keep(this.recent.get(p.project.id), p, now)]))
      this.recentFailed = false
      this.changed()
    })
  }

  /** A project page's read: all the project's files. */
  loadProject(project: string) {
    return this.read(project, project, (answer, old) => {
      if (!answer && !old) {
        this.fullFailed.add(project)
        return this.changed()
      }
      const list = answer?.projects.find((p) => p.project.id === project)
      this.full.set(project, this.keep(this.full.get(project), list ?? { project: { id: project, name: project }, files: [], total: 0, more: false }, Date.now()))
      this.fullFailed.delete(project)
      this.changed()
    })
  }

  opening(project: string, id: string): Opening | undefined {
    return this.openings.get(fileKey(this.computerId, project, id))
  }

  /**
   * Opens a listed file. On this Mac the main process looks it up itself; from another computer it is fetched in chunks
   * into the app's own folder first. A click while it is being opened does nothing.
   */
  async open(project: string, file: HostFile, here: boolean) {
    const bridge = this.bridge()
    const key = fileKey(this.computerId, project, file.id)
    if (!bridge || this.retired || this.openings.get(key)?.kind === 'getting') return
    this.openings.set(key, { kind: 'getting', here, at: Date.now() })
    this.changed()
    let message: string | null = null
    let failed = false
    let refused = false
    try {
      const result = here ? await bridge.open(project, file.id) : await this.fetch(bridge, project, file)
      if (result.error !== null) [failed, message, refused] = [true, result.error, result.error === GONE_WORDS]
    } catch (error) {
      failed = true
      // Only a host's refusal is in words meant for the person; a lost link or a broken chunk is not.
      const status = (error as { status?: number }).status
      message = status && status >= 400 && status < 500 && error instanceof Error ? error.message : null
      refused = message !== null
    }
    if (this.retired) return
    if (failed) this.openings.set(key, { kind: 'failed', here, at: Date.now(), message, refused })
    else this.openings.delete(key)
    this.changed()
  }

  private async fetch(bridge: NonNullable<KithBridge['projectFiles']>, project: string, file: HostFile) {
    const read = (offset: number) => this.link((c) => c.projectFileRead(project, file.id, offset))
    // The listed size may be stale: the first chunk's is the file's.
    let chunk = await read(0)
    const size = chunk.size
    if (!Number.isSafeInteger(size) || size < 0 || size > FILE_LIMIT) throw new Error('Invalid download response')
    const handle = await bridge.begin({ computerId: this.computerId, project, id: file.id, name: file.name, size })
    try {
      for (let offset = 0; ; ) {
        const bytes = decodeFileChunk(chunk, size, offset)
        if (this.retired) throw new Error('Cancelled')
        if (bytes.length) await bridge.write(handle, offset, bytes)
        offset += bytes.length
        if (offset >= size) break
        chunk = await read(offset)
      }
      return await bridge.finish(handle)
    } finally {
      // Does nothing once finished.
      await bridge.cancel(handle).catch(console.error)
    }
  }
}

let scrollTo: string | null = null
/** Work's files line asks the project page it opens to start at Files. */
export function wantFiles(project: string) {
  scrollTo = project
}
export const filesWanted = (project: string) => scrollTo === project
export function clearWantedFiles() {
  scrollTo = null
}
