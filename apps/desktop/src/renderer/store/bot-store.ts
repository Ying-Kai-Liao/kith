import type { LinkCode, MyRoom } from '@shared/host-contract.gen'
import { peopleFor } from './people-store'
import type { HostClient } from '../client/host-client'
import type { QuickEngine } from '@shared/quick-chat'
import {
  asEntry,
  isWorking,
  normalizeBot,
  needsInput,
  type AnalyticsEvent,
  type Bot,
  type BotDraft,
  type DirListing,
  type Entry,
  type GroupDraft,
  type Hello,
  type ScreenState,
  type Usage,
} from '@shared/models'
import { normalizeFolder, roomFolderOf, type PlaceFolder, type PlaceSelection, type ProjectInfo, type StartingFolder } from '@shared/place-folders'
import { partialUpdate } from '@shared/optimistic'
import { mainChatFloor } from '@shared/mirror-window'
import { expireCalls, type IncomingCall } from '@shared/incoming-call'
import { CANT_STOP, failureOf, OWN_TURN, STILL_ENDING, type HeldPhase } from '@shared/held-run'
import { DEFAULT_TURNS } from '@shared/conversation'
import { parsePeek, parsePeeks, type Peek } from '@shared/handoff-peek'
import type { KernelStatus } from '@shared/new-agent'
import { FileDownloads } from './file-downloads'
import { BotSync, sleep } from './bot-sync'
import { coalesced, onWindowFocus } from './rooms-again'
import { FeedPosts } from './feed-posts'
import { ProjectFiles } from './project-files'
import { WorkProjects } from './work-projects'
import { TopicRooms } from './topic-rooms'
import { HeldRetries } from './held-retries'
import { heldSend } from '@shared/held-send'

export { builtInBackendName, type Connection } from './bot-mirror'

/** A file picked in the composer, sent with the next message. */
export interface OutgoingFile {
  id: string
  name: string
  data: Uint8Array
}

/** Anything larger is refused by the computer. */
export const MAX_FILE_SIZE = 100 * 1024 * 1024

export const QUICK_REACTIONS = ['👍', '❤️', '😂', '🎉', '👀', '✅']

/** A row once its chat was read. */
const read = (bot: Bot): Bot => ({ ...bot, unread: 0, ...(bot.unreadPeople == null ? {} : { unreadPeople: 0 }) })

/**
 * One computer's mirror (bots, transcripts), kept by one events stream (catch-up since
 * `rev`, then live). Port of kit's `BotStore`.
 */
export class BotStore extends BotSync {
  readonly fileDownloads = new FileDownloads(() => this.changed())
  /** Topic titles for the main chat's dividers, and the rooms those dividers open. */
  readonly topicRooms = new TopicRooms(() => this.changed(), (op) => this.withLink(op))

  /** The owner's projects (Work, a project's page and its topics). */
  readonly workProjects = new WorkProjects(() => this.changed(), (op) => this.withLink(op))
  readonly projectFiles: ProjectFiles = new ProjectFiles(this.computer.id, () => this.changed(), (op) => this.withLink(op))

  /** The owner's Feed posts (the Feed view). */
  readonly feedPosts = new FeedPosts(() => this.changed(), (op) => this.withLink(op))

  /** Retry on the messages the host held after a restart. */
  readonly heldRetries = new HeldRetries(() => this.changed(), (op) => this.withLink(op), (e) => this.upsert(e), (e) => this.allEntries(e.botId).find((x) => x.id === e.id), (message) => this.setError(message))

  private stopFocus = onWindowFocus(() => void this.refreshMyRooms())

  override retire() { this.stopFocus(); this.roomsAgain.cancel(); this.fileDownloads.retire(); this.projectFiles.retire(); super.retire() }

  private outgoingFiles = new Map<string, OutgoingFile[]>()
  /** The folder picked for a message that has not reached the host yet, so Resend keeps it. */
  private outgoingPlaces = new Map<string, StartingFolder>()
  /** The turns picked for a group message that has not reached the host yet, so Resend keeps them. */
  private outgoingBudgets = new Map<string, number>()
  private outgoingEngines = new Map<string, QuickEngine>()

  /** Where each thread works, as the host last said (`thread`, `setPlaceFolder`); keyed `bot:root`. */
  private threadFolders = new Map<string, PlaceFolder | null>()
  threadFolder(botId: string, root: string) { return this.threadFolders.get(`${botId}:${root}`) ?? null }

  /** `newTask`: in a bot's chat, start a task rather than go on with the current one. */
  send(text: string, botId: string, thread: string | null = null, files: OutgoingFile[] = [], nonce: string = crypto.randomUUID(), pasted: string[] = [], newTask = false, place: StartingFolder | null = null, via: 'call' | null = null, budget: number | null = null, engine: QuickEngine | null = null, followUp?: { queueOnly: true } | { steerEntryId: string }) {
    const trimmed = text.trim()
    if ((!trimmed && !files.length) || this.retired) return
    const data: Entry['data'] = { text: trimmed, status: 'sending', clientNonce: nonce }
    if (newTask) data.newTask = true
    if (followUp) data.followUpDelivery = followUp
    if (pasted.length) data.pasted = pasted
    if (place) this.outgoingPlaces.set(nonce, place)
    if (budget !== null) this.outgoingBudgets.set(nonce, budget)
    if (engine) this.outgoingEngines.set(nonce, engine)
    if (files.length) {
      data.attachments = files.map((f) => ({ id: f.id, name: f.name, size: f.data.length }))
      this.outgoingFiles.set(nonce, files)
    }
    this.upsert({
      id: `local-${nonce}`, seq: Number.MAX_SAFE_INTEGER, botId, threadId: thread, rev: 0, kind: 'user',
      turn: 0, data, createdAt: Date.now(), updatedAt: 0,
    })
    this.changed()
    void (async () => {
      try {
        // Safe to repeat: the computer skips a nonce it already has.
        const e = await this.withLink(async (client) => {
          let ids: string[] | null = null
          const pending = this.outgoingFiles.get(nonce)
          if (pending) {
            ids = []
            for (const file of pending) {
              const id = crypto.randomUUID()
              await client.upload(botId, id, file.name, file.data)
              cacheAttachment(id, file.data)
              ids.push(id)
            }
          }
          // A person's room takes pasted marks but no turn budget (the host refuses it); a room has no tasks, so newTask is dropped.
          const room = this.myRooms.get(botId)
          const quickEngine = this.outgoingEngines.get(nonce) ?? null
          if (room) return client.send(botId, trimmed, nonce, thread, ids, pasted, false, place, via, null, quickEngine, room.stay)
          return client.send(botId, trimmed, nonce, thread, ids, pasted, newTask, place, via, budget, quickEngine, null, null, followUp)
        }, true)
        this.outgoingFiles.delete(nonce)
        this.outgoingPlaces.delete(nonce)
        this.outgoingBudgets.delete(nonce)
        this.outgoingEngines.delete(nonce)
        this.upsert(e)
        this.changed()
      } catch (error) {
        if (this.outgoingFiles.has(nonce)) this.lastError = `Couldn't send the files: ${error instanceof Error ? error.message : error}`
        this.markLocal(nonce, botId, 'failed')
        // A refused room send may mean the stay ended: the room list says so.
        if (this.myRooms.has(botId)) void this.refreshMyRooms()
      }
    })()
  }

  retry(entry: Entry) {
    // A held message is the host's: `send` with its old nonce is skipped as a repeat, without one it is a second message.
    if (heldSend(entry)) return
    const files = (entry.data.clientNonce && this.outgoingFiles.get(entry.data.clientNonce)) || []
    const text = entry.data.text ?? ''
    if (!text && !files.length) return
    this.entries.set(entry.botId, this.allEntries(entry.botId).filter((e) => e.id !== entry.id))
    const place = (entry.data.clientNonce && this.outgoingPlaces.get(entry.data.clientNonce)) || null
    const budget = (entry.data.clientNonce ? this.outgoingBudgets.get(entry.data.clientNonce) : undefined) ?? null
    const engine = (entry.data.clientNonce ? this.outgoingEngines.get(entry.data.clientNonce) : undefined) ?? null
    this.send(text, entry.botId, entry.threadId ?? null, files, entry.data.clientNonce ?? crypto.randomUUID(), entry.data.pasted ?? [], !!engine || !!entry.data.newTask, place, null, budget, engine, entry.data.followUpDelivery)
  }

  discard(entry: Entry) {
    if (heldSend(entry)) return
    if (entry.data.clientNonce) {
      this.outgoingFiles.delete(entry.data.clientNonce)
      this.outgoingPlaces.delete(entry.data.clientNonce)
      this.outgoingBudgets.delete(entry.data.clientNonce)
      this.outgoingEngines.delete(entry.data.clientNonce)
    }
    this.entries.set(entry.botId, this.allEntries(entry.botId).filter((e) => e.id !== entry.id))
    this.changed()
    this.scheduleSave()
  }

  /** Restore a queued draft only once the host confirms it never reached the agent. */
  async editQueued(entry: Entry) {
    try {
      const res = await this.withLink((c) => c.callHost('unsend', { botId: entry.botId, entryId: entry.id }))
      if (!res.entry || asEntry(res.entry).data.status !== 'cancelled') throw new Error('This message is no longer queued.')
      this.upsert(asEntry(res.entry))
      this.setRoutineDraft(entry.botId, entry.data.text ?? '')
      return true
    } catch (error) {
      this.setError(error instanceof Error ? error.message : String(error))
      return false
    }
  }

  /**
   * Takes back a message: one that still waits for its turn (the host marks it cancelled), or in a group room a sent one
   * inside the unsend window (the host answers with the "Message unsent" row). A refusal ("It's too late to unsend this
   * message.") shows as the host words it and leaves the row as it was; a member whose room closed gets the closed view.
   */
  unsend(entry: Entry) {
    this.perform(async (c) => {
      try {
        const res = await c.callHost('unsend', { botId: entry.botId, entryId: entry.id })
        if (res.entry) this.upsert(asEntry(res.entry))
        this.changed()
      } catch (error) {
        if (this.myRooms.has(entry.botId) && error instanceof Error && error.message === "You aren't in that room.") this.closeRoom(entry.botId)
        throw error
      }
    })
  }

  private markLocal(nonce: string, botId: string, status: string) {
    const list = this.entries.get(botId)
    const i = list?.findIndex((e) => e.id === `local-${nonce}`) ?? -1
    if (!list || i < 0) return
    const next = [...list]
    next[i] = { ...next[i]!, data: { ...next[i]!.data, status } }
    this.entries.set(botId, next)
    this.changed()
    this.scheduleSave()
  }

  /** A sent file's bytes: cached after the first fetch (sent files never change). */
  async attachmentData(fileId: string, botId: string): Promise<Uint8Array | null> {
    const cached = attachmentCache.get(fileId)
    if (cached) return cached
    const client = this.live
    if (!client) return null
    try {
      const data = await client.readUpload(botId, fileId)
      cacheAttachment(fileId, data)
      return data
    } catch {
      return null
    }
  }

  /** Stops the bot in its chat, or in the thread on `thread`; its other places keep working. */
  stop(botId: string, thread: string | null = null) {
    // A person's room: the host stops only the turns their own messages started, so a refusal or "nothing of yours is running"
    // is no error to show; a removed seat shows up in the next room list.
    if (this.myRooms.has(botId)) {
      void this.withLink((c) => c.callHost('stop', thread ? { botId, threadId: thread } : { botId }), true).catch(() => this.refreshMyRooms())
      return
    }
    this.perform((c) => c.callHost('stop', thread ? { botId, threadId: thread } : { botId }), true)
  }

  /** The owner's peek at one handoff; null when the host has no record of it (an ask from before the records). */
  async peekHandoff(id: string): Promise<Peek | null> {
    try {
      return parsePeek((await this.withLink((c) => c.call<{ peek?: unknown }>('delegationPeek', { id }))).peek)
    } catch {
      return null
    }
  }

  /** The handoffs still going or waiting on the owner; empty for a host that doesn't have the peek yet or for a member. */
  async openHandoffs(): Promise<Peek[]> {
    if (!this.isOwner) return []
    try {
      return parsePeeks(await this.withLink((c) => c.call('delegationsPeek', {})))
    } catch {
      return []
    }
  }

  /** "Give them 10 more": an ordinary message with turns, from the person (only a person tops a run up). */
  keepGoing(botId: string, turns = DEFAULT_TURNS) {
    this.send('Keep going', botId, null, [], undefined, [], false, null, null, turns)
  }

  /** Reads the group's main-lane conversation again (opening the chat, reconnecting): events alone miss a run that began while away. */
  async refreshConversation(botId: string) {
    const client = this.live
    if (!client) return
    try {
      if (this.conversations.apply(await client.conversationOf(botId))) this.changed()
    } catch {
      // A host from before has no conversation; the live line simply stays away.
    }
  }

  newSession(botId: string) {
    // Owner-only in a room: a person's app offers no control for it, and a stray call must not reach the host.
    if (this.myRooms.has(botId)) return
    this.perform((c) => c.callHost('newSession', { botId }))
  }

  /** The call the person just accepted, until its chat opens and starts the voice call (see `ThreadView`). */
  callToStart: { botId: string; callId: string } | null = null

  /** Accepts an incoming call; false when another device or the timeout got there first. */
  async acceptCall(call: IncomingCall) {
    try {
      await (await this.ready()).callAccept(call.id)
    } catch {
      this.incomingCalls = this.incomingCalls.filter((c) => c.id !== call.id)
      this.changed()
      return false
    }
    this.incomingCalls = this.incomingCalls.filter((c) => c.id !== call.id)
    this.callToStart = { botId: call.botId, callId: call.id }
    this.changed()
    return true
  }

  /** Drops the calls whose ring is over (the host's "missed" may not reach a device that lost the link). */
  expireCalls() {
    const left = expireCalls(this.incomingCalls)
    if (left === this.incomingCalls) return
    this.incomingCalls = left
    this.changed()
  }

  declineCall(call: IncomingCall) {
    this.incomingCalls = this.incomingCalls.filter((c) => c.id !== call.id)
    this.changed()
    this.perform((c) => c.callDecline(call.id))
  }

  /** The accepted call for `botId`, once: the chat that starts it takes it. */
  takeCallStart(botId: string) {
    const start = this.callToStart
    if (start?.botId !== botId) return null
    this.callToStart = null
    return start.callId
  }

  greetCall(callId: string) {
    this.perform((c) => c.callGreet(callId))
  }

  /**
   * The call connected: its chat line goes in now, where the call began. Resolves to the line's id, or null on a
   * computer older than this (or a failure); `finishCall` then writes the old end-of-call line.
   */
  startCall(botId: string): Promise<string | null> {
    return this.withLink((c) => c.callHost('startCall', { botId }))
      .then((r) => r.entry.id)
      .catch(() => null)
  }

  /** The call ended: its length goes on the line `startCall` made. `started` is null when the call never connected. */
  async finishCall(botId: string, started: Promise<string | null> | null, seconds: number) {
    const entryId = await started
    if (started && !entryId) {
      this.logCall(botId, seconds)
      return
    }
    // A computer older than endCall just doesn't learn the call ended; there is no line to write.
    await this.withLink((c) => c.callHost('endCall', { botId, entryId, seconds }), true).catch(() => {})
  }

  logCall(botId: string, seconds: number) {
    this.perform((c) => c.callHost('logCall', { botId, seconds }))
  }

  screenTakeover(on: boolean) {
    this.perform(async (c) => {
      this.screen = await c.call<ScreenState>('screenTakeover', { on })
      this.changed()
    }, true)
  }

  /** Only the computer itself may turn remote screen on. */
  async setScreenEnabled(on: boolean) {
    this.screen = await (await this.ready()).call<ScreenState>('setScreenEnabled', { enabled: on })
    this.changed()
  }

  /** Product analytics on this computer; undefined before hello. */
  get analytics() {
    return this.hello?.analytics
  }

  /** Only the computer itself may change analytics (the host accepts it from loopback). */
  async setAnalytics(enabled: boolean) {
    const res = await (await this.ready()).call<{ enabled: boolean }>('setAnalytics', { enabled })
    if (this.hello) this.hello = { ...this.hello, analytics: res.enabled }
    this.changed()
  }

  /** A one-time code the person sends to their Kith bot as `/link CODE`; asking again gives a fresh one. */
  linkCode() {
    return this.withLink((c) => c.callHost('linkCode', {}))
  }

  /** Whether this person's Schedule cards are also said in their Telegram or Discord chat (on by default); `on` sets it first. */
  scheduleMessages(on?: boolean) {
    return this.withLink((c) => c.callHost('scheduleMessages', on === undefined ? {} : { on })).then((r) => r.on)
  }

  /** Whether the host lets Jev sort a finished reply into a Result card (the owner's switch, off by default); `on` sets it first. */
  replyCards(on?: boolean) {
    const call = async (c: HostClient) =>
      (on === undefined ? await c.call<{ enabled: boolean }>('jevCardsStatus', {}) : await c.call<{ enabled: boolean }>('setJevCards', { enabled: on })).enabled
    return this.ready().then(call)
  }

  /** Fire-and-forget; the host holds it until this computer answers and drops it on a no. */
  track(event: AnalyticsEvent) {
    void this.withLink((c) => c.call('track', { event })).catch((error: unknown) => console.warn(`track ${event} failed`, error))
  }

  /** Toggles the user's reaction; shown at once, then replaced by the host's copy. */
  react(entry: Entry, emoji: string) {
    const list = this.entries.get(entry.botId)
    const i = list?.findIndex((e) => e.id === entry.id) ?? -1
    if (!list || i < 0) return
    const reactions = [...(list[i]!.data.reactions ?? [])]
    const at = reactions.indexOf(emoji)
    if (at >= 0) reactions.splice(at, 1)
    else reactions.push(emoji)
    const next = [...list]
    next[i] = { ...next[i]!, data: { ...next[i]!.data, reactions } }
    this.entries.set(entry.botId, next)
    this.changed()
    const previous = list[i]!.data.reactions
    this.perform(async (c) => {
      const res = await c.callHost('react', { entryId: entry.id, emoji })
      this.upsert(asEntry(res.entry))
      this.changed()
    }, false, () => {
      const now = this.entries.get(entry.botId)
      const at = now?.findIndex((e) => e.id === entry.id) ?? -1
      if (!now || at < 0) return
      const back = [...now]
      back[at] = { ...back[at]!, data: { ...back[at]!.data, reactions: previous } }
      this.entries.set(entry.botId, back)
    })
  }

  respond(entry: Entry, option: string | null) {
    if (this.answering.has(entry.id)) return
    this.answering.set(entry.id, option ?? '')
    this.changed()
    void (async () => {
      try {
        await this.withLink((c) => c.callHost('respondPermission', { entryId: entry.id, optionId: option }), true)
        // The card's own update follows on the events stream; hold the spinner until then.
        await sleep(2000)
      } catch (error) {
        this.lastError = error instanceof Error ? error.message : String(error)
      }
      this.answering.delete(entry.id)
      this.changed()
    })()
  }

  /**
   * Sends a typed key from a Key card. The values pass through here and are kept nowhere (no store field, no mirror,
   * no log); a failure throws the host's own text for the card to show, and the call is never replayed.
   */
  provideSecret(entry: Entry, account: string, values: Record<string, string>) {
    return this.withLink((c) => c.provideSecret(entry.id, account, values))
  }

  /** A Connect card's sign-in begun. Not replayed: a repeat would start a second sign-in. A settled card comes back as the entry's update. */
  async connectStart(entry: Entry) {
    const res = await this.withLink((c) => c.callHost('connectStart', { entryId: entry.id }, 30_000))
    this.takeConnectEntry(res.entry)
    return res
  }

  /** The fields a key app takes, sent once and kept nowhere. */
  async connectFields(entry: Entry, mode: string, fields: Record<string, string>) {
    const res = await this.withLink((c) => c.callHost('connectFields', { entryId: entry.id, mode, fields }, 30_000))
    this.takeConnectEntry(res.entry)
    return res.entry ? asEntry(res.entry) : null
  }

  /** Reads the sign-in's state back and settles the card when it is done; safe to repeat. */
  async connectCheck(entry: Entry) {
    const res = await this.withLink((c) => c.callHost('connectCheck', { entryId: entry.id }), true)
    this.takeConnectEntry(res.entry)
    return res.entry ? asEntry(res.entry) : null
  }

  private takeConnectEntry(entry: unknown) {
    if (!entry) return
    this.upsert(asEntry(entry as Entry))
    this.changed()
  }

  listKeys() {
    return this.withLink((c) => c.listKeys())
  }

  revokeKey(agent: string, service: string, profile: string) {
    return this.withLink((c) => c.revokeKey(agent, service, profile))
  }

  grantKey(agent: string, service: string, profile: string) {
    return this.withLink((c) => c.grantKey(agent, service, profile))
  }

  openKeyCard(service: string, profile: string, grant: string) {
    return this.withLink((c) => c.openKeyCard(service, profile, grant))
  }

  allowedRules(agent: string) {
    return this.withLink((c) => c.allowedRules(agent))
  }

  removeAllowedRule(agent: string, id: string) {
    return this.withLink((c) => c.removeAllowedRule(agent, id))
  }

  /** Remove on a live This session grant: no confirm. The card and tool rows change when the host's update arrives. */
  removeSessionGrant(id: string) {
    void this.withLink((c) => c.removeSessionGrant(id)).catch((error: unknown) => {
      this.lastError = error instanceof Error ? error.message : String(error)
      this.changed()
    })
  }

  /**
   * The owner's Stop on a card's held row: ends the old run holding the card's session. One at a time per session (a second
   * click, or the same session's other card, does nothing while it runs). The rows close when the host clears `held` on
   * the entries, not here.
   */
  stopHolder(entry: Entry) {
    const held = entry.data.held
    if (!held || this.holderPhases.get(held.session)?.kind === 'stopping') return
    this.holderPhases.set(held.session, { kind: 'stopping' })
    this.changed()
    void (async () => {
      let phase: HeldPhase | null = null
      try {
        const res = await this.withLink((c) => c.stopHolder(held.session), true)
        if (res.ownTurn) phase = OWN_TURN
        else if (res.stillEnding) phase = STILL_ENDING
        else if (res.cantStop) phase = CANT_STOP
        else if (res.stopped) this.stoppedRuns.set(entry.id, { kind: held.kind, at: new Date() })
      } catch (error) {
        phase = failureOf(error, this.hostName)
      }
      if (phase) this.holderPhases.set(held.session, phase)
      else this.holderPhases.delete(held.session)
      this.changed()
    })()
  }

  /** Saves the user's version of a handoff that hasn't been sent; whether it did. */
  async editHandoff(entry: Entry, text: string) {
    try {
      await this.withLink((c) => c.callHost('editHandoff', { entryId: entry.id, text }), true)
      return true
    } catch (error) {
      this.lastError = error instanceof Error ? error.message : String(error)
      this.changed()
      return false
    }
  }

  /**
   * Keeps a quick chat as a real agent named `name`. The host makes it with kith and syncs the roster, so its bot is
   * here when this returns; a refusal (name taken, bad name) throws the host's own words.
   */
  async keepAsAgent(root: Entry, name: string) {
    const res = await this.withLink((c) => c.keepScratchThread(root.botId, root.id, name.trim()))
    this.onRosterChanged?.()
    return res
  }

  /** Whether the kernel can run, as the host last said; null before the first answer or on a host that can't say. */
  kernel: KernelStatus | null = null
  private kernelChecking: Promise<KernelStatus | null> | null = null

  /** Asks the host whether the kernel can run (`refresh`: now, not its short-lived copy). Never throws: an old host just leaves it unknown. */
  checkKernel(refresh = false): Promise<KernelStatus | null> {
    if (this.kernelChecking && !refresh) return this.kernelChecking
    const run = (async () => {
      try {
        const status = await (await this.ready()).kernelStatus(refresh)
        this.kernel = status
      } catch {
        this.kernel = null
      }
      this.kernelChecking = null
      this.changed()
      return this.kernel
    })()
    this.kernelChecking = run
    return run
  }

  /**
   * Makes a kith agent and returns its bot: the host's answer, or the roster's once it has it (the host syncs the roster
   * itself, so this waits a few seconds at most). Null when none came (its engine isn't one the host runs). A refusal
   * throws the host's own words.
   */
  async newKithAgent(params: Record<string, string>): Promise<{ agent: string; bot: Bot | null }> {
    const res = await this.withLink((c) => c.newKithAgent(params))
    let bot = res.bot ?? (res.botId ? this.bots.get(res.botId) ?? null : null)
    if (bot && !this.bots.has(bot.id)) this.bots.set(bot.id, bot)
    if (!bot) bot = await this.waitForAgentBot(res.agent)
    this.onRosterChanged?.()
    this.changed()
    return { agent: res.agent, bot }
  }

  /** Writes a flagged native row out as a folder and returns where (owner only). Again overwrites the bundle in place. */
  async exportHostBot(botId: string): Promise<string> {
    const res = await this.withLink((c) => c.call<{ path: string }>('exportHostBot', { botId }, 60_000))
    return res.path
  }

  /** The roster's bot for kith agent `agent`, asking the host to look now and waiting a few seconds for its event. */
  async waitForAgentBot(agent: string): Promise<Bot | null> {
    const find = () => [...this.bots.values()].find((b) => b.hqAgent === agent && b.kind !== 'group') ?? null
    await this.withLink((c) => c.call('syncHqBots', {}, 60_000)).catch(() => {})
    for (let i = 0; i < 10; i++) {
      const bot = find()
      if (bot) return bot
      await sleep(500)
    }
    return find()
  }

  /** Folds the room from this message on into a topic card (owner only); a refusal throws the host's own text. */
  makeTopic(entry: Entry, title: string) {
    return this.topicCall((c) => c.callHost('makeTopic', { botId: entry.botId, entryId: entry.id, title }))
  }

  renameTopic(entry: Entry, title: string) {
    return this.topicCall((c) => c.callHost('renameTopic', { botId: entry.botId, entryId: entry.id, title }))
  }

  /** Puts a topic's rows back in the room as they were. */
  unfoldTopic(entry: Entry) {
    return this.topicCall((c) => c.callHost('unfoldTopic', { botId: entry.botId, entryId: entry.id }))
  }

  /** A topic call, not replayed; the answer's entry goes in at once (the host's event for it is the same revision). */
  private async topicCall(op: (c: HostClient) => Promise<{ entry?: Parameters<typeof asEntry>[0] | null }>) {
    const res = await this.withLink(op)
    if (res.entry) this.upsert(asEntry(res.entry))
    this.changed()
  }

  /** Carries on with the bot's current conversation instead of the handoff. */
  keepConversation(entry: Entry) {
    if (this.answering.has(entry.id)) return
    this.answering.set(entry.id, 'handoff')
    this.changed()
    void (async () => {
      try {
        await this.withLink((c) => c.callHost('keepConversation', { entryId: entry.id }), true)
      } catch (error) {
        this.lastError = error instanceof Error ? error.message : String(error)
      }
      this.answering.delete(entry.id)
      this.changed()
    })()
  }

  /** The roster's "Mark as read": the chat and all its threads. */
  markAllRead(botId: string) {
    const bot = this.bots.get(botId)
    if (!bot || bot.unread <= 0) return
    this.bots.set(botId, read(bot))
    this.changed()
    this.perform(async (c) => {
      await c.callHost('markRead', { botId, threadId: null, all: true })
      this.onRoomRead(botId)
    }, true)
  }

  /** The owner's notifications switch for a group. */
  setNotify(bot: Bot, notify: boolean) {
    this.patchBot(bot, { notify })
  }

  /** Mute changes on their way, by room, so a list read in the meantime can't undo one on screen. */
  private muting = new Map<string, boolean>()

  /** An invited person's own mute for a group: shown at once, put back when the host can't be told. */
  async muteRoom(id: string, muted: boolean): Promise<boolean> {
    const before = this.myRooms.get(id)?.muted
    if (before == null) return false
    this.muting.set(id, muted)
    this.showMuted(id, muted)
    try {
      await this.withLink((c) => c.muteRoom(id, muted), true)
      return true
    } catch {
      // A later press owns the switch now.
      if (this.muting.get(id) === muted) this.showMuted(id, before)
      return false
    } finally {
      if (this.muting.get(id) === muted) this.muting.delete(id)
    }
  }

  private showMuted(id: string, muted: boolean) {
    const room = this.myRooms.get(id)
    const bot = this.bots.get(id)
    if (!room || !bot) return
    this.myRooms = new Map(this.myRooms).set(id, { ...room, muted })
    // A new row object: the list's rows redraw only for one.
    this.bots.set(id, { ...bot })
    this.changed()
    this.scheduleSave()
  }

  private roomsAgain = coalesced(() => void this.refreshMyRooms())

  protected override onRoomEntry(botId: string) {
    // A room not listed yet has no row either: one they were just added to.
    if (!this.isOwner && (this.myRooms.has(botId) || !this.bots.has(botId))) this.roomsAgain.soon()
  }

  protected override onRoomRead(botId: string) {
    const bot = this.bots.get(botId)
    if (!this.myRooms.has(botId) || !bot || bot.unread <= 0) return
    // No read back from here: a count that didn't drop would then be marked and read for ever.
    this.bots.set(botId, read(bot))
    this.changed()
  }

  private patchBot(bot: Bot, change: Partial<BotDraft>) {
    const current = this.bots.get(bot.id)
    if (current) this.bots.set(bot.id, { ...current, ...change } as Bot)
    this.changed()
    // Only the changed key goes out (the host merges), so a stale local copy can't revert other edits.
    this.perform((c) => c.call('updateBot', partialUpdate(bot.id, change)), true, () => {
      const now = this.bots.get(bot.id)
      if (!now) return
      const back: Record<string, unknown> = {}
      for (const key of Object.keys(change)) back[key] = (bot as unknown as Record<string, unknown>)[key]
      this.bots.set(bot.id, { ...now, ...back } as Bot)
    })
  }

  setPinned(bot: Bot, pinned: boolean) {
    this.patchBot(bot, { pinned })
  }

  /** Whether the bot may see and use the computer's screen. */
  setComputer(bot: Bot, computer: boolean) {
    this.patchBot(bot, { computer })
  }

  /** Whether the bot uses the memory all bots share. */
  setSharedMemory(bot: Bot, sharedMemory: boolean) {
    this.patchBot(bot, { sharedMemory })
  }

  /** Whether the bot's harness keeps its own memory on beside Kith's. */
  setHarnessMemory(bot: Bot, harnessMemory: boolean) {
    this.patchBot(bot, { harnessMemory })
  }

  setHidden(bot: Bot, hidden: boolean) {
    this.patchBot(bot, { hidden })
  }

  /** The roster as the user dragged it, top first: shown at once, then saved on the host. */
  reorder(ids: string[]) {
    const before = new Map<string, number>()
    ids.forEach((id, position) => {
      const bot = this.bots.get(id)
      if (!bot) return
      before.set(id, bot.position)
      this.bots.set(id, { ...bot, position })
    })
    this.changed()
    this.perform((c) => c.call('reorderBots', { ids }), true, () => {
      for (const [id, position] of before) {
        const bot = this.bots.get(id)
        if (bot) this.bots.set(id, { ...bot, position })
      }
    })
  }

  delete(bot: Bot) {
    const kept = this.entries.get(bot.id)
    this.composerDrafts.removeBot(bot.id)
    this.bots.delete(bot.id)
    this.entries.delete(bot.id)
    this.onRosterChanged?.()
    this.changed()
    this.perform((c) => c.call('deleteBot', { botId: bot.id }), true, () => {
      this.bots.set(bot.id, bot)
      if (kept) this.entries.set(bot.id, kept)
      this.onRosterChanged?.()
    })
  }

  /** Creates a group chat (or opens the one these bots already share; with a `requestId` never that one) and selects it. */
  async createGroup(name: string, description: string, members: string[], labels: string[] = [], requestId?: string) {
    const draft: GroupDraft = { kind: 'group', name, description, members, ...(labels.length ? { labels } : {}), ...(requestId ? { requestId } : {}) }
    const res = await (await this.ready()).call<{ bot: Bot }>('createBot', draft)
    this.bots.set(res.bot.id, res.bot)
    this.selection = res.bot.id
    this.onRosterChanged?.()
    this.changed()
    return res.bot
  }

  async updateGroup(draft: GroupDraft) {
    const res = await (await this.ready()).call<{ bot: Bot }>('updateBot', draft)
    this.bots.set(res.bot.id, res.bot)
    this.changed()
  }

  /** Takes one bot out of a group; an automatic "Alice, Bob" name follows the new roster. */
  removeMember(group: Bot, memberId: string) {
    const members = group.members.filter((m) => m !== memberId)
    const autoName = (ids: string[]) => ids.map((id) => this.bots.get(id)?.name).join(', ')
    const name = group.name === autoName(group.members) ? autoName(members) : group.name
    this.bots.set(group.id, { ...group, name, members })
    this.changed()
    const draft: GroupDraft = { id: group.id, kind: 'group', name, description: group.description, members, pinned: group.pinned }
    this.perform((c) => c.call('updateBot', draft), true, () => {
      if (this.bots.has(group.id)) this.bots.set(group.id, group)
    })
  }

  async loadThread(botId: string, root: string) {
    if (!this.client) return
    try {
      const res = await this.client.thread(botId, root)
      for (const e of res.entries) this.upsert(e)
      this.conversations.apply(res.conversation)
      this.threadFolders.set(`${botId}:${root}`, normalizeFolder(res.folder))
      this.changed()
    } catch (error) {
      this.reportFailure('load the thread', error)
    }
  }

  private reportFailure(what: string, error: unknown) {
    console.warn(`Couldn't ${what}`, error)
    this.setError(`Couldn't ${what}: ${error instanceof Error ? error.message : String(error)}`)
  }

  /** The history between a bot and one peer. Never upserted: old notices would break `loadOlder`'s paging. */
  async botConversation(botId: string, peerId: string): Promise<Entry[]> {
    return (await this.ready()).botConversation(botId, peerId)
  }

  async save(draft: BotDraft) {
    const client = await this.ready()
    // The host makes no host-native bot any more: a new agent is `newKithAgent`, a new room is `createGroup`.
    if (!draft.id) throw new Error('Make an agent with New agent')
    const res = await client.call<{ bot: Bot }>('updateBot', { ...draft, model: draft.model ?? null })
    this.bots.set(res.bot.id, res.bot)
    this.onRosterChanged?.()
    this.changed()
    return res.bot
  }

  async refreshBackends() {
    if (!this.client || !this.hello) return
    try {
      const res = await this.client.call<{ backends: Hello['backends'] }>('refreshBackends', {}, 60_000)
      this.hello = { ...this.hello, backends: res.backends }
      this.changed()
    } catch {}
  }

  async listDirs(path: string | null) {
    return (await this.ready()).call<DirListing>('listDirs', { path })
  }

  async projects(refresh = false) {
    const res = await (await this.ready()).projects(refresh)
    if (!res.error) {
      this.knownProjects = res.projects
      this.changed()
    }
    return res
  }

  async recentFolders() {
    return (await this.ready()).recentFolders()
  }

  async registerProject(id: string, path: string) {
    return (await this.ready()).registerProject(id, path)
  }

  /** Points a place (a bot's chat, or the thread on `threadId`) at a folder; the host starts it fresh. */
  async setPlaceFolder(botId: string, selection: PlaceSelection, threadId: string | null = null) {
    const res = await (await this.ready()).setPlaceFolder(botId, selection, { threadId })
    const folder = normalizeFolder(res.folder)
    if (threadId) this.threadFolders.set(`${botId}:${threadId}`, folder)
    else {
      const bot = this.bots.get(botId)
      if (bot) this.bots.set(botId, { ...bot, folder })
    }
    this.changed()
    return folder
  }

  /** The owner's projects as last loaded, to tell a room whose project has no folder here (null: not loaded yet). */
  private knownProjects: ProjectInfo[] | null = null
  private loadingProjects = false

  /**
   * The room's project chip and row, from the group's own `project`, for the owner of a room on this computer. Null
   * (nothing shown) for a member or a room someone else owns. Never a member agent's lane.
   */
  roomFolder(groupId: string): PlaceFolder | null {
    const room = this.bots.get(groupId)
    if (!this.isOwner || this.myRooms.has(groupId) || room?.kind !== 'group') return null
    if (room.project && this.knownProjects === null) void this.loadKnownProjects()
    return roomFolderOf(room.project, this.knownProjects)
  }

  private async loadKnownProjects() {
    if (this.loadingProjects) return
    this.loadingProjects = true
    try {
      await this.projects()
    } catch {
    } finally {
      this.loadingProjects = false
    }
  }

  /** Points every owner agent in the room at a project, or back to its own folder; the host starts them fresh. */
  async setRoomProject(groupId: string, selection: { project: string } | { clear: true }) {
    const res = await (await this.ready()).setRoomProject(groupId, selection)
    const room = this.bots.get(groupId)
    if (room) this.bots.set(groupId, { ...room, project: res.project ?? null })
    this.changed()
    return res.project ?? null
  }

  async refreshUsage() {
    if (this.retired || !this.client) return
    try {
      this.usage = await this.client.call<Usage>('usage', { refresh: true })
      this.changed()
    } catch (error) {
      this.reportFailure('refresh usage', error)
    }
  }

  async loadOlder(botId: string) {
    if (!this.client || this.historyComplete.has(botId)) return
    // From where the held main chat is unbroken: an old task root a catch-up brought for its replies would skip the gap.
    const first = mainChatFloor(this.allEntries(botId)) ?? Number.MAX_SAFE_INTEGER
    try {
      const older = await this.client.history(botId, first, 100)
      if (older.length < 100) this.historyComplete.add(botId)
      for (const e of older) this.upsert(e)
      this.changed()
    } catch (error) {
      this.reportFailure('load older messages', error)
    }
  }

  /** An invited person's own chat with a granted agent; opens it. */
  async startChat(agent: string) {
    try {
      const { bot } = await this.withLink((c) => c.startChat(agent))
      const next = normalizeBot(bot)
      this.bots.set(next.id, next)
      this.onRosterChanged?.()
      this.setSelection(next.id)
    } catch (error) {
      this.lastError = error instanceof Error ? error.message : String(error)
      this.changed()
    }
  }

  protected override knownPerson(person: string) {
    return peopleFor(this).people.find((p) => p.personId === person)?.name
  }

  /** Names again: the owner's People list, and the history of each chat on screen. */
  protected override onResync() {
    const people = peopleFor(this)
    if (this.isOwner && people.supported !== false) void people.load()
    const client = this.client
    if (!client) return
    const views = [...this.readingViews.values()]
    for (const id of new Set([this.selection, ...views.map((v) => v.botId)])) {
      if (!id) continue
      // Only rows already held are renamed by this; a refusal (a room that closed) is the room list's to say.
      void client.history(id, Number.MAX_SAFE_INTEGER, 100).then((entries) => {
        if (this.closedRooms.has(id)) return
        for (const e of entries) if (this.allEntries(id).some((held) => held.id === e.id)) this.upsert(e)
        this.changed()
      }).catch(() => {})
    }
    for (const view of views) if (view.thread) void this.loadThread(view.botId, view.thread)
  }

  /**
   * An invited person's rooms: each becomes a group in the roster (no member bots; the room's agents are `myRooms`).
   * A room missing from the answer is closed for them: its cache goes and an open view shows the closed state.
   */
  override async refreshMyRooms() {
    if (this.isOwner || !this.client || this.retired) return
    let rooms: MyRoom[]
    try {
      rooms = await this.client.myRooms()
    } catch {
      return // a host before rooms with people (or the setting off) has none
    }
    const next = new Map(rooms.map((r) => {
      const muted = this.muting?.get(r.id)
      return [r.id, muted === undefined ? r : { ...r, muted }]
    }))
    for (const id of this.myRooms.keys()) if (!next.has(id)) this.closeRoom(id)
    // A person's cached rooms that no list names (the app was closed meanwhile) are closed too.
    for (const b of [...this.bots.values()]) if (b.kind === 'group' && !b.hqAgent && !next.has(b.id) && !this.isOwner && b.members.length === 0) this.closeRoom(b.id)
    for (const r of rooms) {
      this.closedRooms.delete(r.id)
      // A removed-and-added-again person has a new stay: what the old one showed is dropped before the room is read again.
      const stay = this.myRooms.get(r.id)?.stay
      if (stay !== r.stay) {
        // A room seen for the first time keeps what the stream already brought: the host sends only this stay's.
        if (stay !== undefined) this.entries.delete(r.id)
        this.historyComplete.delete(r.id)
      }
      const old = this.bots.get(r.id)
      const last = this.chat(r.id).at(-1)
      this.bots.set(r.id, normalizeBot({ ...(old ?? {}), id: r.id, kind: 'group', name: r.name, members: [], unread: Math.max(0, r.unread ?? 0), unreadPeople: r.unreadPeople, ...(last ? { lastAt: last.createdAt } : {}) } as Parameters<typeof normalizeBot>[0]))
    }
    this.myRooms = next
    this.myRoomsRead = true
    this.onRosterChanged?.()
    this.changed()
    this.scheduleSave()
    // A read in flight can carry the count of a chat that is on screen.
    for (const r of rooms) if ((r.unread ?? 0) > 0) this.acknowledgeVisible(r.id)
  }

  /** The room is gone for this person (left, removed, closed): the cache is dropped and the view says so. */
  closeRoom(id: string) {
    const name = this.bots.get(id)?.name
    if (name) this.closedRoomNames.set(id, name)
    this.myRooms.delete(id)
    this.bots.delete(id)
    this.entries.delete(id)
    this.closedRooms.add(id)
    this.onRosterChanged?.()
    this.changed()
    this.scheduleSave()
  }

  /** A room's messages the person may see; a refusal means the room closed under them. */
  async loadRoom(id: string) {
    if (!this.client || !this.myRooms.has(id)) return
    try {
      for (const e of await this.client.history(id, Number.MAX_SAFE_INTEGER, 100)) this.upsert(e)
      this.changed()
    } catch (error) {
      // The host's refusal (403) or the room missing from a fresh list closes it; a dropped link only retries later.
      const status = (error as { status?: number }).status
      if (status === 403 || status === 404) this.closeRoom(id)
      else await this.refreshMyRooms()
    }
  }

  async leaveRoom(id: string) {
    try {
      await this.withLink((c) => c.leaveRoom(id))
      this.closeRoom(id)
    } catch (error) {
      this.lastError = error instanceof Error ? error.message : String(error)
      await this.refreshMyRooms()
    }
  }

  setSelection(id: string | null) {
    this.selection = id
    this.changed()
  }

  consumeRoutineDraft(botId: string) {
    const value = this.routineDrafts.get(botId)
    if (value !== undefined) {
      this.routineDrafts.delete(botId)
      this.changed()
    }
    return value
  }

  stageFiles(botId: string, files: { name: string; data: Uint8Array }[]) {
    this.stagedFiles.set(botId, [...(this.stagedFiles.get(botId) ?? []), ...files])
    this.changed()
  }

  takeStagedFiles(botId: string) {
    const files = this.stagedFiles.get(botId)
    if (files) {
      this.stagedFiles.delete(botId)
      this.changed()
    }
    return files
  }

  setRoutineDraft(botId: string, text: string) {
    this.routineDrafts.set(botId, text)
    this.changed()
  }
}

// ponytail: in-memory attachment cache; a disk cache (main process) if relaunches refetching hurts.
const attachmentCache = new Map<string, Uint8Array>()
function cacheAttachment(id: string, data: Uint8Array) {
  attachmentCache.set(id, data)
}

export { isWorking, needsInput }

/** `linkCode`: the code and when it stops working (epoch milliseconds); the host RPC contract's. */
export type { LinkCode }
