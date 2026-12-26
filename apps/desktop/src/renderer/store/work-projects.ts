import type { Received, WorkAnswer, WorkCounts } from '@shared/host-contract.gen'
import { isUnsupportedHost } from '../../shared/kith-info.ts'
import type { HostClient } from '../client/host-client'
import type { Page, WorkPart } from '../views/project/model'

/**
 * The owner's projects on one computer: the sections of `workItems` (Work and a project's topics) and
 * the page each project is bound to (`projectPage`). Owner only; a host without either answers an error and the app
 * keeps the plain list.
 */
export class WorkProjects {
  sections: WorkPart[] = []
  version = 0
  /** What the latest good read left out (Work's footer). */
  counts: WorkCounts = { agentRunsWithoutYou: 0, smallChats: 0 }
  /** A read has come back, or the host has no Work at all: until then Work shows loading. */
  answered = false
  /** The latest read didn't come back. The sections stay from `readAt`. */
  failed = false
  readAt: number | null = null
  private reads = 0
  /**
   * The newest read that has come back. An older one is dropped, so overlapping reloads can't write old sections over
   * new. One still on its way counts for nothing: a silent computer takes longer to fail than the 30 s between reads.
   */
  private landed = 0

  private readonly changed: () => void
  private readonly link: <T>(op: (c: HostClient) => Promise<T>) => Promise<T>

  constructor(changed: () => void, link: <T>(op: (c: HostClient) => Promise<T>) => Promise<T>) {
    this.changed = changed
    this.link = link
  }

  /** Reads Work again. A read that fails keeps the list and marks the computer; a host without Work is not a failure. */
  async load() {
    const read = ++this.reads
    let work: Received<WorkAnswer>
    try {
      work = await this.link((c) => c.workItems())
    } catch (error) {
      if (read < this.landed) return
      this.landed = read
      const old = isUnsupportedHost(error)
      // Only a change is announced, so a computer that stays silent doesn't redraw the app every 30 s.
      if (old ? this.answered && !this.failed : this.failed) return
      this.answered ||= old
      this.failed = !old
      this.changed()
      return
    }
    if (read < this.landed) return
    this.landed = read
    this.sections = work.sections
    this.counts = work.counts ?? { agentRunsWithoutYou: 0, smallChats: 0 }
    this.answered = true
    this.failed = false
    this.readAt = Date.now()
    this.version++
    this.changed()
  }

  /** A project's page; null (the unbound page) when the call fails or the host doesn't have the method. */
  async page(project: string): Promise<Page | null> {
    try {
      return await this.link((c) => c.projectPage(project))
    } catch {
      return null
    }
  }

  /** The project page's dock: a new task in `botId`'s chat that belongs to `project`. */
  send(botId: string, text: string, project: string) {
    return this.link((c) => c.sendInProject(botId, text, project))
  }

  topicsOf(project: string) {
    return this.sections.find((s) => s.project?.id === project)?.topics ?? []
  }
}
