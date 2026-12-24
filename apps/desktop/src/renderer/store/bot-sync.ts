import type { HostVersion } from '@shared/compat'
import { mirrorStamp } from '@shared/mirror-stamp'
import { sendOrRollback } from '@shared/optimistic'
import { isChat, type AccessRequest, type CloudStatus, type Entry } from '@shared/models'
import { callPresence } from './call-presence'
import { reduceCalls } from '@shared/incoming-call'
import { isOutsideLoadedWindow, snapshotFloors } from '@shared/mirror-window'
import { HostClient, HostError, type HostEvent } from '../client/host-client'
import { BotMirror, type Connection } from './bot-mirror'

const DROP_GRACE = 5000
const INITIAL_GRACE = 1000
const ACTION_PATIENCE = 20_000
const MISMATCH_RECHECK = 30_000

export const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
const same = (a: Connection, b: Connection) => a.kind === b.kind && JSON.stringify(a) === JSON.stringify(b)

/** Each chat's entries that `keep` accepts; chats left empty go. */
function keptEntries(entries: Map<string, Entry[]>, keep: (e: Entry) => boolean) {
  const kept = new Map<string, Entry[]>()
  for (const [id, list] of entries) {
    const rest = list.filter(keep)
    if (rest.length) kept.set(id, rest)
  }
  return kept
}

/**
 * The link half of `BotStore`: the events stream (catch-up since `rev`, then live), connection
 * graces, waiting for the link before an action, and read acknowledgements.
 */
export class BotSync extends BotMirror {
  private heldDrop: Connection | null = null
  private dropTimer: ReturnType<typeof setTimeout> | null = null
  private closeEvents: (() => void) | null = null
  private eventsLoop = 0
  private rewound = false
  /** The `since` the current events connection asked for, and the per-bot floors snapshotted at its `hello`. */
  private requestedSince = 0
  private floors = new Map<string, number>()
  private readingViews = new Map<string, { botId: string; thread: string | null }>()

  // MARK: lifecycle

  retire() {
    this.retired = true
    this.composerDrafts.retire()
    this.stopTransport()
    if (this.saveTimer) clearTimeout(this.saveTimer)
    this.onRosterChanged = null
    this.onComputerChanged = null
    this.onBotGuests = null
    this.client = null
    this.selection = null
  }

  start() {
    this.restartStream()
  }

  restartStream() {
    if (this.retired) return
    this.stopTransport()
    if (this.connection.kind !== 'online') this.setConnection({ kind: 'connecting' })
    const transport = this.makeTransport()
    this.client = new HostClient(transport)
    this.hostRoute = this.isLoopback ? 'loopback' : this.fixedRoute
    this.runEvents(this.client)
  }

  private stopTransport() {
    this.eventsLoop++
    this.closeEvents?.()
    this.closeEvents = null
    if (this.dropTimer) clearTimeout(this.dropTimer)
    this.dropTimer = null
    this.heldDrop = null
  }

  /** Give initial connection failures a second to recover and online drops five seconds. */
  private setConnection(next: Connection) {
    const transient = next.kind === 'connecting' || next.kind === 'offline' || next.kind === 'computerOffline'
    const recovering = next.kind === 'online' && (this.connection.kind !== 'online' || this.heldDrop !== null)
    const initialFailure = this.connection.kind === 'connecting' && transient && next.kind !== 'connecting'
    if (transient && (this.connection.kind === 'online' || initialFailure)) {
      const grace = this.connection.kind === 'online' ? DROP_GRACE : INITIAL_GRACE
      this.heldDrop = next
      if (!this.dropTimer) {
        this.dropTimer = setTimeout(() => {
          this.dropTimer = null
          const held = this.heldDrop
          this.heldDrop = null
          if (held && !this.retired) {
            this.connection = held
            this.changed()
          }
        }, grace)
      }
      return
    }
    if (this.dropTimer) clearTimeout(this.dropTimer)
    this.dropTimer = null
    this.heldDrop = null
    if (!same(next, this.connection)) {
      this.connection = next
      this.changed()
    }
    if (recovering) for (const scope of this.readingViews.values()) this.markRead(scope.botId, scope.thread)
  }

  /** Events (catch-up since `rev`, then live) for as long as the store lives. */
  private runEvents(client: HostClient) {
    const loop = ++this.eventsLoop
    let backoff = 1000
    const alive = () => loop === this.eventsLoop && !this.retired
    const attempt = async () => {
      if (!alive()) return
      try {
        await this.beforeConnect?.(client)
        if (!alive()) return
        await this.refreshHello(client)
        if (!alive()) return
        if (this.mismatch) {
          this.setConnection({ kind: 'online' })
          await sleep(MISMATCH_RECHECK)
          return void attempt()
        }
        if (this.isLoopback) {
          try {
            this.accessRequests = (await client.call<{ requests: AccessRequest[] }>('accessRequests')).requests
          } catch {}
          try {
            this.cloud = await client.call<CloudStatus>('cloudStatus')
          } catch {}
          this.changed()
        }
        // After the hello the role is known, so the model knows which half to read; a pending bot survives a restart this way.
        this.onBotGuests?.('connect')
        void this.refreshMyRooms()
        if (!alive()) return
        await new Promise<void>((resolve, reject) => {
          this.requestedSince = this.rev
          this.floors = new Map()
          this.closeEvents = client.events(
            this.requestedSince,
            'desktop',
            (event) => {
              if (!alive()) return
              this.setConnection({ kind: 'online' })
              backoff = 1000
              this.apply(event)
            },
            (error) => (error ? reject(error) : resolve()),
          )
        })
      } catch (error) {
        if (!alive()) return
        const explained = this.explain?.(error) ?? null
        const message = explained?.message ?? (error instanceof Error ? error.message : String(error))
        // Access to a relayed Mac was removed (the link's word, not a lease that may come back): shown as such, and no
        // retry until the person asks again. Any other 401 on a relayed Mac keeps retrying.
        const removed = !this.isLoopback && error instanceof HostError && error.isAccessRemoved
        this.setConnection(removed ? { kind: 'unauthorized', message } : { kind: 'offline', message })
        if (explained?.final || removed || (this.isLoopback && error instanceof HostError && error.status === 401)) return
      }
      if (!alive()) return
      await sleep(backoff)
      backoff = Math.min(backoff * 2, 20_000)
      void attempt()
    }
    void attempt()
  }

  /** An invited person's rooms; `BotStore` reads them. */
  async refreshMyRooms(): Promise<void> {}

  /** Resubscribes from the current `rev` on the same link. */
  private restartEvents() {
    if (!this.client) return
    this.closeEvents?.()
    this.runEvents(this.client)
  }

  private async refreshHello(client: HostClient) {
    const h = await client.hello()
    if (this.retired) return
    this.hello = h
    this.noteHostVersion({ version: h.version, protocol: h.protocol, minProtocol: h.minProtocol })
    if (this.isLoopback) this.updateComputer((c) => ({ ...c, name: h.name, device: h.device ?? c.device }))
    this.changed()
  }

  private noteHostVersion(next: HostVersion) {
    const cached = this.cacheStamp !== null && this.cacheStamp !== mirrorStamp(this.appVersion, next.version)
    if (cached || (this.hostVersion && this.hostVersion.version !== next.version)) {
      // A different host version or app build: data may carry new fields, so fetch it all again.
      this.refetchAll()
      this.rewound = false
      this.unreadable = false
    }
    this.cacheStamp = null
    this.hostVersion = next
  }

  private apply(event: HostEvent) {
    switch (event.type) {
      case 'hello':
        if (this.hostId && this.hostId !== event.hostId) this.resetMirror()
        this.hostId = event.hostId
        this.usage = event.usage
        this.screen = event.screen
        // The host repeats the calls still ringing right after a hello.
        this.incomingCalls = []
        if (event.rev < this.rev) this.rev = 0
        this.floors = snapshotFloors(this.entries, this.rev === 0 ? 0 : this.requestedSince)
        break
      case 'bot':
        if (this.closedRooms.has(event.bot.id)) break
        this.bots.set(event.bot.id, event.bot)
        this.bump(event.bot.rev)
        this.onRosterChanged?.()
        if (event.bot.unread > 0) this.acknowledgeVisible(event.bot.id)
        break
      case 'botDeleted':
        this.composerDrafts.removeBot(event.id)
        this.bots.delete(event.id)
        this.entries.delete(event.id)
        this.floors.delete(event.id)
        this.bump(event.rev)
        if (this.selection === event.id) this.selection = null
        this.onRosterChanged?.()
        break
      case 'entry':
        // Old entries re-stamped by the host (new rev) belong to history paging, not the live window.
        if (!this.isBelowFloor(event.entry) && !this.closedRooms.has(event.entry.botId)) this.upsert(event.entry)
        this.bump(event.entry.rev)
        this.acknowledgeVisible(event.entry.botId, event.entry)
        break
      case 'conversation':
        this.conversations.apply(event.conversation)
        break
      case 'usage':
        this.usage = event.usage
        break
      case 'screen':
        this.screen = event.screen
        break
      case 'accessRequests':
        this.accessRequests = event.requests
        break
      case 'cloud':
        this.cloud = event.cloud
        break
      case 'botRequest':
      case 'botUpdated':
        this.onBotGuests?.('event')
        break
      case 'call':
        if (event.ringing && callPresence.active > 0) this.perform((c) => c.callDecline(event.call.id))
        else this.incomingCalls = reduceCalls(this.incomingCalls, event)
        break
      case 'resync':
        this.restartEvents()
        break
      case 'undecodable':
        // Never skip past data we couldn't read: rewind once and fetch everything again.
        if (!this.rewound) {
          this.rewound = true
          this.refetchAll()
          this.restartEvents()
        } else if (!this.unreadable) {
          this.unreadable = true
          if (this.mismatch) this.restartEvents()
        }
        break
    }
    this.changed()
    this.scheduleSave()
  }

  private resetMirror() {
    this.composerDrafts.clear()
    this.bots = new Map()
    this.entries = keptEntries(this.entries, (e) => e.id.startsWith('local-'))
    this.selection = null
    this.onRosterChanged?.()
    this.rev = 0
    this.hostId = null
    this.historyComplete = new Set()
    this.floors = new Map()
    this.conversations.clear()
    this.screen = null
    this.incomingCalls = []
    this.saveCache()
  }

  /**
   * Fetches everything again from rev 0. That catch-up brings only each chat's newest entries, so the
   * main-chat ones held now go too: an older one kept would hide the gap from `loadOlder`, which pages
   * from the oldest one held. Threads (loaded whole when opened) and messages still sending stay.
   */
  private refetchAll() {
    this.rev = 0
    this.entries = keptEntries(this.entries, (e) => !!e.threadId || e.id.startsWith('local-'))
    this.historyComplete = new Set()
  }

  private isBelowFloor(e: Entry) {
    const held = this.allEntries(e.botId).some((x) => x.id === e.id)
    return isOutsideLoadedWindow(this.floors.get(e.botId), held, e)
  }

  private bump(r: number) {
    this.rev = Math.max(this.rev, r)
  }

  // MARK: link

  protected get live(): HostClient | null {
    return this.connection.kind === 'online' && !this.heldDrop && !this.retired ? this.client : null
  }

  /** The client once the link is up. A reconnect in progress is waited out (headers show it). */
  async ready(deadline = Date.now() + ACTION_PATIENCE): Promise<HostClient> {
    let counted = false
    let retried = false
    try {
      while (!this.retired) {
        if (this.live) return this.live
        switch (this.connection.kind) {
          case 'online':
          case 'connecting':
            break
          case 'offline':
            if (!retried) {
              retried = true
              this.restartStream()
              break
            }
            throw HostError.unreachable()
          case 'unpaired':
            throw HostError.unreachable()
          case 'computerOffline':
            throw new HostError(0, 'Your computer is offline.')
          case 'unauthorized':
            throw new HostError(401, this.connection.message)
        }
        if (Date.now() >= deadline) break
        if (!counted) {
          counted = true
          this.waiting++
          this.changed()
        }
        await sleep(100)
      }
      throw HostError.unreachable()
    } finally {
      if (counted) {
        this.waiting--
        this.changed()
      }
    }
  }

  /** Runs `op` once the link is up; with `replay`, a call the link dropped under is tried again. */
  protected async withLink<T>(op: (c: HostClient) => Promise<T>, replay = false): Promise<T> {
    const deadline = Date.now() + ACTION_PATIENCE
    for (;;) {
      const client = await this.ready(deadline)
      try {
        return await op(client)
      } catch (error) {
        if (replay && error instanceof HostError && error.isTransient && Date.now() < deadline) {
          await sleep(500)
          continue
        }
        throw error
      }
    }
  }

  /** `rollback` undoes an optimistic local change when the host refuses or can't be reached. */
  protected perform(op: (c: HostClient) => Promise<unknown>, replay = false, rollback?: () => void) {
    void sendOrRollback(() => this.withLink(op, replay), rollback, (message) => { this.lastError = message }).then(() => this.changed())
  }

  /** Views register while visible. Multiple windows may read the same conversation. */
  setReading(token: string, botId: string, thread: string | null, active: boolean) {
    if (active) {
      this.readingViews.set(token, { botId, thread })
      if (this.connection.kind === 'online') this.markRead(botId, thread)
    } else {
      this.readingViews.delete(token)
    }
  }

  protected acknowledgeVisible(botId: string, entry?: Entry) {
    if (this.connection.kind !== 'online') return
    const seen = new Set<string>()
    for (const scope of this.readingViews.values()) {
      if (scope.botId !== botId) continue
      if (entry && (!isChat(entry) || (entry.threadId ?? null) !== scope.thread)) continue
      const key = `${scope.botId}/${scope.thread}`
      if (seen.has(key)) continue
      seen.add(key)
      this.markRead(botId, scope.thread)
    }
  }

  markRead(botId: string, thread: string | null = null) {
    // A person in a room marks their own marker only; the host moves nothing of the owner's.
    if (this.myRooms.has(botId)) return this.markRoomRead(botId, thread)
    void (async () => {
      if (!this.live) await sleep(INITIAL_GRACE)
      const client = this.live
      if (!client) return
      try {
        await client.callHost('markRead', { botId, threadId: thread, all: false })
      } catch {
        // The visible scope is acknowledged again when the link recovers.
      }
    })()
  }

  private readingRooms = new Set<string>()

  private markRoomRead(botId: string, thread: string | null) {
    // One call at a time per room: the poll and a focus can ask together.
    if (this.readingRooms.has(botId)) return
    this.readingRooms.add(botId)
    void (async () => {
      try {
        if (!this.live) await sleep(INITIAL_GRACE)
        const client = this.live
        if (!client) return
        await client.callHost('markRead', { botId, threadId: thread, all: false })
        const room = this.myRooms.get(botId)
        if (room?.unread) {
          this.myRooms.set(botId, { ...room, unread: 0 })
          const row = this.bots.get(botId)
          if (row) this.bots.set(botId, { ...row, unread: 0 })
          this.changed()
        }
      } catch {
        // A refusal may be a closed room (the list says so) or a host before the method (nothing to show).
        await this.refreshMyRooms()
      } finally {
        this.readingRooms.delete(botId)
      }
    })()
  }
}
