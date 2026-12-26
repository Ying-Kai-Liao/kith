import type { SendFrom, WorkTopic } from '@shared/host-contract.gen'
import type { Entry } from '@shared/models'
import type { HostClient } from '../client/host-client'

/** Newest entries of a topic one open reads; the room shows its own page of these. */
const ROOM_FETCH = 200

/** The room's entries as one list: what was fetched and what the store has live for the topic, by id (the higher rev wins). */
export function mergeRoom(fetched: Entry[], live: Entry[]): Entry[] {
  const byId = new Map<string, Entry>()
  for (const e of [...fetched, ...live]) {
    const known = byId.get(e.id)
    if (!known || e.rev >= known.rev) byId.set(e.id, e)
  }
  return [...byId.values()]
}

/**
 * Moves whenever the live entries do. The host turns a reply final by updating the same entry, so the count alone would
 * leave a room on the old copy; `rev` is host-wide, so any update raises the newest.
 */
export const liveVersion = (live: Entry[]): string => `${live.length}:${live.reduce((m, e) => Math.max(m, e.rev), 0)}`

/**
 * Topics as the main chat and a room read them: the title each divider shows (from the owner's Work) and the entries of
 * a room opened by a divider. Owner only; a member's host answers neither, and the divider keeps its plain title.
 */
export class TopicRooms {
  private topics = new Map<string, WorkTopic>()
  private rooms = new Map<string, Entry[]>()
  private asked = false
  version = 0

  constructor(private readonly changed: () => void, private readonly link: <T>(op: (c: HostClient) => Promise<T>) => Promise<T>) {}

  titleOf = (topicId: string) => this.topics.get(topicId)?.title
  topic = (topicId: string) => this.topics.get(topicId)
  entries = (topicId: string) => this.rooms.get(topicId) ?? []

  /** Reads the topics' titles once, and again when `force` (a divider for a topic not named yet). */
  async loadTitles(force = false) {
    if (this.asked && !force) return
    this.asked = true
    try {
      const work = await this.link((c) => c.workItems())
      this.topics = new Map(work.sections.flatMap((s) => s.topics).map((t) => [t.id, t]))
      this.bump()
    } catch {
      // A host without Work: dividers read "Chat".
    }
  }

  /** Opens a topic's room: its newest entries, every thread's. */
  async open(topicId: string) {
    const entries = await this.link((c) => c.topicEntries(topicId, null, ROOM_FETCH))
    this.rooms.set(topicId, entries)
    this.bump()
  }

  /** What the message box sends: a new task in `botId`'s chat that belongs to the room's topic, `from` one of its threads. */
  async send(topicId: string, botId: string, text: string, from: SendFrom) {
    const entry = await this.link((c) => c.send(botId, text, crypto.randomUUID(), null, null, [], false, null, null, null, null, null, from))
    this.rooms.set(topicId, mergeRoom(this.entries(topicId), [entry]))
    this.bump()
    return entry
  }

  private bump() {
    this.version++
    this.changed()
  }
}
