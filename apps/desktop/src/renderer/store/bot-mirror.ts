import { ConversationBook } from '@shared/conversation'
import type { IncomingCall } from '@shared/incoming-call'
import type { MyRoom } from '@shared/host-contract.gen'
import { mirrorStamp } from '@shared/mirror-stamp'
import { roomAgentName } from '@shared/room-people'
import { checkHost, PROTOCOL, type HostVersion, type VersionMismatch } from '@shared/compat'
import {
  type AccessRequest,
  type Bot,
  type CloudStatus,
  type Computer,
  type Entry,
  type Hello,
  type ScreenState,
  type Usage,
} from '@shared/models'
import type { HostClient, HostRoute, HostTransport } from '../client/host-client'
import { Observable } from '../lib/observable'
import { ComposerDrafts } from '@shared/composer-drafts'
import { canLoadHistory } from '@shared/mirror-window'
import type { HeldPhase } from '@shared/held-run'
import { quickChatBot } from '@shared/quick-chat'
import { dropPhotos } from './photo-disk'
import { guestPrompts, macRole, visibleBots, type GrantedAgent, type GuestPrompt, type MacRole } from '@shared/mac-role'

export type Connection =
  | { kind: 'unpaired' }
  | { kind: 'connecting' }
  | { kind: 'online' }
  | { kind: 'computerOffline'; lastSeen: number | null }
  | { kind: 'offline'; message: string }
  | { kind: 'unauthorized'; message: string }

/**
 * The state half of `BotStore`: one computer's mirror (bots, transcripts), the selectors views
 * read, entry merging and the on-device cache.
 */
export class BotMirror extends Observable {
  computer: Computer
  connection: Connection = { kind: 'connecting' }
  hostRoute: HostRoute | null = null
  client: HostClient | null = null
  hello: Hello | null = null
  hostVersion: HostVersion | null = null
  bots = new Map<string, Bot>()
  /** An invited person's group rooms (`myRooms`): each shown as a group in the roster, with the stay its posts must carry. Never persisted. */
  myRooms = new Map<string, MyRoom>()
  /** The host has answered `myRooms` once: an empty map then means none, not unknown. */
  myRoomsRead = false
  /** A room that went away under an open view: the view shows the one neutral closed state. */
  closedRooms = new Set<string>()
  closedRoomNames = new Map<string, string>()
  entries = new Map<string, Entry[]>()
  /** The room conversations of the group chats (owner's app only: the host sends them to nobody else). */
  conversations = new ConversationBook()
  usage: Usage = { providers: [] }
  screen: ScreenState | null = null
  accessRequests: AccessRequest[] = []
  cloud: CloudStatus | null = null
  historyComplete = new Set<string>()
  /** Agents ringing the person right now (see `shared/incoming-call`). */
  incomingCalls: IncomingCall[] = []
  routineDrafts = new Map<string, string>()
  /** Files picked in the sidebar's dock for a chat; its composer takes them. */
  stagedFiles = new Map<string, { name: string; data: Uint8Array }[]>()
  readonly composerDrafts: ComposerDrafts
  lastError: string | null = null
  /** A kit view selected a bot on this store (new chat, editor); the account picks it up. */
  selection: string | null = null
  /** A thread to open once its chat is on screen (the bot detail's conversation rows); the chat view takes it. */
  pendingThread: { botId: string; root: string } | null = null
  /** Permission cards whose answer is on its way, with the chosen option. */
  answering = new Map<string, string>()
  /** Per session, how a Stop of the old run holding it stands (the cards of one session share it). Absent while idle. */
  holderPhases = new Map<string, HeldPhase>()
  /** Per approved card, the old run its owner stopped from it: the transcript's "Stopped the old … run" divider. */
  stoppedRuns = new Map<string, { kind: string; at: Date }>()

  /** How a relayed Mac is reached (set by whoever builds the store); loopback stores say so themselves. */
  fixedRoute: HostRoute | null = null
  /** What the cloud and this device's kept invite say about this Mac before its own hello answers (relayed Macs only). */
  roleHint: { cloudRole: 'owner' | 'member' | null; hasToken: boolean } = { cloudRole: null, hasToken: false }
  /** Runs on every (re)connect before the first host call: an invited device shows its invite here. */
  beforeConnect: ((client: HostClient) => Promise<void>) | null = null
  /** Words for an error the Mac answers with on purpose; `final` stops the retrying until the person acts. */
  explain: ((error: unknown) => { message: string; final: boolean } | null) | null = null
  /** Access to this Mac was removed and what was mirrored from it is gone. */
  dropped = false

  onRosterChanged: (() => void) | null = null
  /** Run when the host says to read again what has no entry of its own (people, their photos). */
  readonly resyncListeners = new Set<() => void>()
  onComputerChanged: ((c: Computer) => void) | null = null
  /** Bots from outside: read them again on every (re)connect (`connect`) and when the host says one changed (`event`). */
  onBotGuests: ((why: 'connect' | 'event') => void) | null = null

  protected waiting = 0
  protected rev = 0
  protected hostId: string | null = null
  protected retired = false
  protected unreadable = false
  protected saveTimer: ReturnType<typeof setTimeout> | null = null
  protected cacheStamp: string | null = null

  constructor(
    computer: Computer,
    readonly isLoopback: boolean,
    protected makeTransport: () => HostTransport,
    protected appVersion = window.kith.appVersion,
    readonly contextId = 'local',
  ) {
    super()
    this.computer = computer
    this.composerDrafts = new ComposerDrafts(localStorage, `kith-drafts-v1-${JSON.stringify([contextId, computer.id])}`,
      () => this.setError("Couldn't save the draft on this device. Your text is still here; keep this window open until you send or copy it."))
    this.loadCache()
  }

  // MARK: derived

  get isOffline() {
    const k = this.connection.kind
    return k === 'computerOffline' || k === 'offline' || k === 'unauthorized'
  }

  /** Loopback has no relay mailbox. */
  get canQueue() {
    return false
  }

  /** What headers show: a reconnect the grace period keeps quiet reads "Connecting…" while an action waits. */
  get shownConnection(): Connection {
    return this.waiting > 0 && this.connection.kind === 'online' ? { kind: 'connecting' } : this.connection
  }

  /**
   * The account's name for this computer (the cloud's row), set by the app model; null off the account. It wins over the host's
   * hello: the host reports its own name on every connect, so an owner's rename would otherwise show only until the next one.
   */
  cloudName: string | null = null

  setCloudName(name: string | null) {
    if (name === this.cloudName) return
    this.cloudName = name
    this.changed()
  }

  get hostName() {
    return this.cloudName || this.hello?.name || this.computer.name
  }

  get mismatch(): VersionMismatch | null {
    if (!this.hostVersion) return null
    const found = checkHost(this.hostVersion)
    if (found) return found
    // Data this app can't read from a host on a newer protocol level.
    const newer = (this.hostVersion.protocol ?? 0) > PROTOCOL
    if (this.unreadable && newer) return { kind: 'updateApp' }
    return null
  }

  /** The agents this account holds on this Mac when it is someone else's; null on an owner's. */
  get granted(): GrantedAgent[] | null {
    return this.isLoopback ? null : (this.hello?.grantedAgents ?? null)
  }

  /** This account's part on this Mac: the host's own list wins, then the cloud's row and a kept invite. */
  get role(): MacRole {
    return this.isLoopback ? 'owner' : macRole({ granted: this.granted, ...this.roleHint })
  }

  get isOwner() {
    return this.role === 'owner'
  }

  /** The current name of a person a card is about; `BotStore` has the People list. */
  protected knownPerson(_person: string): string | undefined {
    return undefined
  }

  /** Cards from outside the roster waiting for this account (guests' for the owner, a card lane's for its approver); not bots, so no unread and no fake bots. */
  get guestPrompts(): GuestPrompt[] {
    return guestPrompts(this.entries, this.bots, this.isOwner, (id) => this.knownPerson(id))
  }

  /** Roster order: pinned first, then where the user dragged them, then most recent activity. */
  get roster(): Bot[] {
    return visibleBots([...this.bots.values()].filter((b) => !this.myRooms.has(b.id)), this.granted).concat([...this.myRooms.keys()].flatMap((id) => this.bots.get(id) ?? [])).filter((b) => !b.hidden).sort((a, b) => Number(!!a.builtin) - Number(!!b.builtin) || Number(b.pinned) - Number(a.pinned) || a.position - b.position || b.lastAt - a.lastAt)
  }

  /** The built-in scratch bot Quick chat talks to; none on a kernel from before it, or on a computer that isn't yours. */
  get quickChatBot(): Bot | undefined {
    return this.isOwner ? quickChatBot([...this.bots.values()]) : undefined
  }

  /** Asks the chat view to open this thread when its chat is (or comes) on screen. */
  requestThread(botId: string, root: string | null) {
    this.pendingThread = root ? { botId, root } : null
    this.changed()
  }

  get hiddenBots(): Bot[] {
    return [...this.bots.values()].filter((b) => b.hidden).sort((a, b) => a.name.localeCompare(b.name))
  }

  backendName(id: string) {
    return this.hello?.backends.find((b) => b.id === id)?.name ?? builtInBackendName(id)
  }

  /** A bot's or group's main chat (thread replies are left out). */
  chat(botId: string) {
    return (this.entries.get(botId) ?? []).filter((e) => !e.threadId)
  }

  allEntries(botId: string) {
    return this.entries.get(botId) ?? []
  }

  canLoadOlder(botId: string) {
    return canLoadHistory(this.allEntries(botId), this.historyComplete.has(botId))
  }

  replies(botId: string, root: string) {
    return (this.entries.get(botId) ?? []).filter((e) => e.threadId === root)
  }

  members(group: Bot) {
    return group.members.map((id) => this.bots.get(id)).filter((b): b is Bot => !!b)
  }

  authorName(id: string | null | undefined) {
    // An invited person has no row for the room's agents: their name comes from `myRooms`.
    return (id && (this.bots.get(id)?.name ?? roomAgentName(this.myRooms.values(), id))) || 'A deleted bot'
  }

  /** The latest thinking of the turn running in a chat (`thread` null) or thread. */
  currentThinking(botId: string, thread: string | null) {
    const list = this.allEntries(botId)
    for (let i = list.length - 1; i >= 0; i--) {
      const e = list[i]!
      if ((e.threadId ?? null) !== thread) continue
      if (e.kind === 'user' || (e.kind === 'agent' && e.data.final === true)) return null
      if (e.kind === 'thought' && e.data.text) return e.data.text
    }
    return null
  }

  get connectionLabel() {
    switch (this.shownConnection.kind) {
      case 'online':
        return this.mismatch ? 'Needs update' : 'Connected'
      case 'connecting':
        return 'Connecting…'
      case 'computerOffline':
      case 'offline':
        return 'Offline'
      case 'unauthorized':
        return 'No access'
      case 'unpaired':
        return 'Not paired'
    }
  }

  updateComputer(change: (c: Computer) => Computer) {
    const next = change({ ...this.computer })
    if (JSON.stringify(next) === JSON.stringify(this.computer)) return
    this.computer = next
    this.onComputerChanged?.(next)
    this.changed()
  }

  protected upsert(e: Entry) {
    const list = [...(this.entries.get(e.botId) ?? [])]
    const i = list.findIndex((x) => x.id === e.id)
    if (i >= 0) {
      // A late API response mustn't undo a newer SSE update.
      if (e.rev < list[i]!.rev) return
      list[i] = e
    } else {
      // Replace the optimistic copy of a message we sent.
      const nonce = e.kind === 'user' ? e.data.clientNonce : undefined
      const filtered = nonce ? list.filter((x) => x.id !== `local-${nonce}`) : list
      const last = filtered[filtered.length - 1]
      if (last && last.seq > e.seq && e.seq > 0) {
        const at = filtered.findIndex((x) => x.seq > e.seq)
        filtered.splice(at < 0 ? filtered.length : at, 0, e)
      } else {
        filtered.push(e)
      }
      this.entries.set(e.botId, filtered)
      return
    }
    this.entries.set(e.botId, list)
  }

  setError(message: string | null) {
    this.lastError = message
    this.changed()
  }

  // MARK: cache (instant launch, offline reading)

  private get cacheKey() {
    return `kith-mirror-${this.contextId}-${this.computer.id}`
  }

  private loadCache() {
    try {
      const raw = localStorage.getItem(this.cacheKey)
      if (!raw) return
      const cache = JSON.parse(raw) as { stamp?: string; hostId?: string; rev: number; bots: Bot[]; rooms?: MyRoom[]; entries: Entry[] }
      this.cacheStamp = cache.stamp ?? ''
      this.hostId = cache.hostId ?? null
      this.rev = cache.rev
      this.bots = new Map(cache.bots.map((b) => [b.id, b]))
      // A person's rooms are kept with their stay, so the first fresh list after a launch can close what is gone and drop what a new stay replaced.
      this.myRooms = new Map((cache.rooms ?? []).map((r) => [r.id, r]))
      const grouped = new Map<string, Entry[]>()
      for (const e of cache.entries) grouped.set(e.botId, [...(grouped.get(e.botId) ?? []), e])
      this.entries = grouped
    } catch {}
  }

  /** Access to this Mac is gone: what was mirrored from it (chats, cache) goes too, and nothing writes it back. */
  dropData() {
    if (this.saveTimer) clearTimeout(this.saveTimer)
    this.saveTimer = null
    this.bots = new Map()
    this.entries = new Map()
    this.hello = null
    this.rev = 0
    this.retired = true
    this.dropped = true
    try {
      localStorage.removeItem(this.cacheKey)
    } catch {}
    void dropPhotos((_, computer) => computer === this.computer.id)
    this.changed()
  }

  protected scheduleSave() {
    if (this.retired) return
    if (this.saveTimer) clearTimeout(this.saveTimer)
    this.saveTimer = setTimeout(() => this.saveCache(), 2000)
  }

  saveCache() {
    if (this.retired) return
    // Keep the newest 200 entries per bot; older ones page in from the host.
    const kept: Entry[] = []
    for (const list of this.entries.values()) {
      kept.push(...list.filter((e) => !e.id.startsWith('local-')).slice(-200))
      kept.push(...list.filter((e) => e.id.startsWith('local-') && e.data.status === 'failed'))
    }
    const cache = { stamp: mirrorStamp(this.appVersion, this.hello?.version ?? ''), hostId: this.hostId, rev: this.rev, bots: [...this.bots.values()], rooms: [...this.myRooms.values()], entries: kept }
    try {
      localStorage.setItem(this.cacheKey, JSON.stringify(cache))
    } catch {}
  }
}

export function builtInBackendName(id: string) {
  switch (id) {
    case 'claude':
      return 'Claude Code'
    case 'codex':
      return 'Codex'
    case 'opencode':
      return 'OpenCode'
    case 'grok':
      return 'Grok Build'
    case 'gemini':
      return 'Gemini CLI'
    default:
      return 'Custom agent'
  }
}
