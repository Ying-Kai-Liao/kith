import type { Received, WorkAnswer } from '@shared/host-contract.gen'
import type { HostClient } from '../client/host-client'
import type { Page, WorkPart } from '../views/project/model'

/**
 * The owner's projects on one computer: the sections of `workItems` (Board's Projects list and a project's topics) and
 * the page each project is bound to (`projectPage`). Owner only; a host without either answers an error and the app
 * keeps the plain list.
 */
export class WorkProjects {
  sections: WorkPart[] = []
  version = 0
  /** Chats the answer leaves out as too small to be topics. */
  smallChats = 0
  /** The newest read started; an answer to an older one is dropped so overlapping reloads can't write old sections over new. */
  private reads = 0

  private readonly changed: () => void
  private readonly link: <T>(op: (c: HostClient) => Promise<T>) => Promise<T>

  constructor(changed: () => void, link: <T>(op: (c: HostClient) => Promise<T>) => Promise<T>) {
    this.changed = changed
    this.link = link
  }

  /** Reads Work again; a host without it leaves the list as it was. */
  async load() {
    const read = ++this.reads
    let work: Received<WorkAnswer>
    try {
      work = await this.link((c) => c.workItems())
    } catch {
      return
    }
    if (read !== this.reads) return
    this.sections = work.sections
    this.smallChats = work.counts?.smallChats ?? 0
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
