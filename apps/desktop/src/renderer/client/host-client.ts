import { clampTurns, parseConversation, type Conversation } from '@shared/conversation'
import { parseCall, type IncomingCall } from '@shared/incoming-call'
import { parseAgentPeople, parseAgentUsage, parseBotsCap, parsePersonCap, parseUsageReport, type AgentPeople, type AgentUsage, type AtLimit, type BotsCap, type PersonCap, type Period, type UsageReport } from '@shared/usage-limits'
import type { CallError } from '@shared/ipc'
import type { RelayCallError } from '@shared/relay'
import { parseBackups, type Backups } from '@shared/backups'
import { parseAccountAdd, parseAccounts, type AccountAdd, type Accounts, type Policy } from '@shared/accounts'
import { parseBotGuest, parseBotGuests, parseBotRequest, parseCreatedBotInvite, type BotGuest, type BotProvider, type CreatedBotInvite } from '@shared/bot-guests'
import { parseKeys, type KeyRow } from '@shared/secret-card'
import { parseAllowed, type AllowedList } from '@shared/kith-access'
import type { StopHolderResult } from '@shared/held-run'
import {
  parseDiff, parseHistory, parseMemoryList, parseRead, parseSave, parseTidyUps, parseUndo,
  type HqMemoryDiff, type HqMemoryList, type HqMemoryRead, type HqMemoryVersion, type HqSaveResult, type HqTidyUp, type HqUndoResult,
} from '@shared/hq-memory'
import { parseAvailable, parseMarket, parsePreview, parseTools, type AvailableConnector, type InstallPreview, type KithTools, type MarketBot } from '@shared/kith-tools'
import { isUnsupportedHost, parseAccessLedger, parseAddedSite, parseKithInfoResult, parseSearchResult, type AccessGrant, type KithInfoResult, type KithSearchResult } from '@shared/kith-info'
import { parseKithRoutineListing, parseKithRoutineResult, parseKithRoutineRuns, type KithRoutineListing, type KithRoutineResult, type KithRoutineRun } from '../views/routines/kith-routines'
import { isAccessRemoved, parseGranted } from '@shared/mac-role'
import { parseAudit, parseCreatedInvite, parseInvites, parsePeople, type AuditRow, type CreatedInvite, type PendingInvite, type Person, type Role } from '@shared/people'
import { threadWriterCode, threadWriterMessage, type TakeOverResult, type ThreadWriterCode } from '@shared/thread-writer'
import type { QuickEngine } from '@shared/quick-chat'
import { parseKernelStatus, parseNewAgentResult, type KernelStatus, type NewAgentResult } from '@shared/new-agent'
import type { PlaceFolder, PlaceSelection, ProjectInfo, RecentFolder, StartingFolder } from '@shared/place-folders'
import { METHODS, receive, type FeedParams, type HidePostParams, type ProjectFilesParams, type MethodName, type SendFrom, type Params, type Received, type Results, type ShareAgentParams } from '@shared/host-contract.gen'
import {
  asEntry,
  normalizeBot,
  normalizeScreen,
  type AccessRequest,
  type Bot,
  type CloudStatus,
  type Entry,
  type Hello,
  type ScreenState,
  type Usage,
} from '@shared/models'

/** What `kithScheduleSave` takes. `draft` is the body the editor sends `routineSchedule` to preview. */
export interface KithScheduleSave {
  botId: string
  id?: string
  task: string
  cron?: string
  tz?: string
  draft?: unknown
  name?: string
  timeout?: number
  model?: string
  effort?: string
  harness?: string
}

/** How a client reaches a host API: loopback (this computer's own host or an SSH tunnel), or the Kith cloud relay. */
export type HostRoute = 'loopback' | 'direct' | 'relay'

export class HostError extends Error {
  constructor(
    readonly status: number,
    message: string,
    /** The relay link's word for why (`accessRemoved`, `leaseExpired`, ...), or `refused` for a definite no from the Mac. */
    readonly code?: string,
  ) {
    super(message)
  }

  /** Access to a relayed Mac is gone for good (not a lease that may be renewed). */
  get isAccessRemoved() {
    return isAccessRemoved(this.status, this.code)
  }

  static unreachable() {
    return new HostError(0, "Can't reach your computer. Is it on and connected to the internet?")
  }

  /** The link failed, not the request: the same call can work once the computer is reachable again. */
  get isTransient() {
    return this.status === 0
  }
}

/** A refusal about who holds a thread: a send to one open in a terminal, or a take-over the terminal's work stops. */
export class ThreadWriterError extends HostError {
  constructor(
    readonly writerCode: ThreadWriterCode,
    from: HostError,
  ) {
    super(from.status, threadWriterMessage(from.message), from.code)
  }
}

/** Turns a host 409 about the thread's writer into a `ThreadWriterError`; anything else passes through. */
function typedWriterError(error: unknown): unknown {
  const code = threadWriterCode(error)
  return code && error instanceof HostError ? new ThreadWriterError(code, error) : error
}

export interface HostTransport {
  call(method: string, body: unknown, timeoutMs: number): Promise<unknown>
  /** Each element is one event's JSON (what SSE puts after `data:`). */
  stream(path: string, onData: (line: string) => void, onEnd: (error: HostError | null) => void): () => void
}

export class LoopbackTransport implements HostTransport {
  constructor(
    readonly baseURL: string,
    private token: string,
  ) {}

  async call(method: string, body: unknown, timeoutMs: number) {
    try {
      return await window.kith.host.call(this.baseURL, this.token, method, body, timeoutMs)
    } catch (e) {
      const error = e as CallError
      throw new HostError(error.status ?? 0, error.status === 401 ? "This device isn't allowed on that computer anymore." : error.message)
    }
  }

  stream(path: string, onData: (line: string) => void, onEnd: (error: HostError | null) => void) {
    return window.kith.host.stream(`${this.baseURL}${path}`, this.token, onData, (error) =>
      onEnd(error ? new HostError(error.status, error.message) : null),
    )
  }
}

/**
 * Another Mac over the Kith cloud relay. The encrypted channel lives in the main process (shared by every window);
 * this only carries calls and the event stream across the bridge, with the same errors as the loopback transport so a
 * dropped link looks the same to the stores (status 0, retry) and a host's own refusal passes through unchanged.
 */
export class RelayTransport implements HostTransport {
  constructor(
    readonly computerId: string,
    /** The Mac's own Ed25519 key (b64url); it must hash to `computerId`. */
    private signKey: string,
  ) {}

  async call(method: string, body: unknown, timeoutMs: number) {
    try {
      return await window.kith.relay.call(this.computerId, this.signKey, method, body, timeoutMs)
    } catch (e) {
      const error = e as Partial<RelayCallError>
      throw new HostError(error.status ?? 0, error.message ?? HostError.unreachable().message, error.code)
    }
  }

  /** `path` is `/events?since=&client=`, like the loopback SSE; the relay carries it as the `events` subscription. */
  stream(path: string, onData: (line: string) => void, onEnd: (error: HostError | null) => void) {
    const url = new URL(path, 'http://relay.invalid')
    const sub = url.pathname.replace(/^\//, '')
    const body = sub === 'events' ? { since: Number(url.searchParams.get('since') ?? 0), client: url.searchParams.get('client') ?? '' } : null
    return window.kith.relay.stream(this.computerId, this.signKey, sub, body, onData, (error) =>
      onEnd(error ? new HostError(error.status, error.message, error.code) : null),
    )
  }
}

export type HostEvent =
  | { type: 'hello'; hostId: string; rev: number; usage: Usage; screen: ScreenState | null }
  | { type: 'bot'; bot: Bot }
  | { type: 'botDeleted'; id: string; rev: number }
  | { type: 'entry'; entry: Entry }
  | { type: 'usage'; usage: Usage }
  | { type: 'screen'; screen: ScreenState }
  | { type: 'accessRequests'; requests: AccessRequest[] }
  | { type: 'cloud'; cloud: CloudStatus }
  | { type: 'resync' }
  /** A room conversation opened, was charged, changed speaker or ended (owner's apps only). */
  | { type: 'conversation'; conversation: Conversation }
  /** A bot from outside asks the owner to let it in; only a trigger to read `bots` again. */
  | { type: 'botRequest'; bot: BotGuest }
  /** A bot guest changed state (owner of the computer and the bot's owner get it). */
  | { type: 'botUpdated'; bot: BotGuest }
  /** An agent is calling (ringing), or a call stopped ringing (answered, declined, missed). */
  | { type: 'call'; call: IncomingCall; ringing: boolean }
  /** An event this app version couldn't read (host newer/older than the app). */
  | { type: 'undecodable'; kind: string }

export function parseEvent(line: string): HostEvent | null {
  let raw: Record<string, unknown>
  try {
    raw = JSON.parse(line) as Record<string, unknown>
  } catch {
    return null
  }
  const type = raw.type
  switch (type) {
    case 'hello':
      return {
        type,
        hostId: (raw.hostId as string) ?? '',
        rev: (raw.rev as number) ?? 0,
        usage: (raw.usage as Usage) ?? { providers: [] },
        screen: normalizeScreen(raw.screen as ScreenState | undefined),
      }
    case 'bot': {
      const bot = raw.bot as (Bot & { deleted?: boolean }) | undefined
      if (!bot || typeof bot.id !== 'string') return { type: 'undecodable', kind: 'bot' }
      if (bot.deleted) return { type: 'botDeleted', id: bot.id, rev: bot.rev ?? 0 }
      return { type, bot: normalizeBot(bot) }
    }
    case 'entry': {
      const entry = raw.entry as Entry | undefined
      if (!entry || typeof entry.id !== 'string' || typeof entry.botId !== 'string') return { type: 'undecodable', kind: 'entry' }
      return { type, entry: { ...entry, data: entry.data ?? {} } }
    }
    case 'usage':
      return raw.usage ? { type, usage: raw.usage as Usage } : null
    case 'screen': {
      const screen = normalizeScreen(raw.screen as ScreenState | undefined)
      return screen ? { type, screen } : null
    }
    case 'accessRequests':
      return { type, requests: (raw.requests as AccessRequest[]) ?? [] }
    case 'cloud':
      return raw.cloud ? { type, cloud: raw.cloud as CloudStatus } : null
    case 'resync':
      return { type }
    case 'conversation': {
      // An unreadable one is skipped: the live line comes back with the next report or the next history read.
      const conversation = parseConversation(raw)
      return conversation ? { type, conversation } : null
    }
    case 'botRequest': {
      const bot = parseBotRequest(raw.bot)
      return bot ? { type, bot } : null
    }
    case 'botUpdated': {
      const bot = parseBotGuest(raw.bot)
      return bot ? { type, bot } : null
    }
    case 'call': {
      const parsed = parseCall(raw)
      return parsed ? { type, ...parsed } : null
    }
    default:
      return null
  }
}

/** Typed host calls (host/src/api/); anything else goes through `call`. */
export class HostClient {
  readFile(entryId: string, fileId: string, offset: number): Promise<{ data: string; size: number }> {
    return this.call('readFile', { entryId, fileId, offset })
  }

  constructor(readonly transport: HostTransport) {}

  call<T>(method: string, body: unknown = {}, timeoutMs = 20_000): Promise<T> {
    return this.transport.call(method, body, timeoutMs) as Promise<T>
  }

  /**
   * A method of the host RPC contract (serve/contract/host): what it takes is the contract's, and its answer is read as
   * the contract says (`receive`: a word this app doesn't know reads as its enum declares, a left-out list is empty).
   */
  async callHost<M extends MethodName>(method: M, params: Params[M], timeoutMs = 20_000): Promise<Received<Results[M]>> {
    const raw = await this.transport.call(method, params, timeoutMs)
    return receive(METHODS[method].result, raw) as Received<Results[M]>
  }

  /** A method renamed with tidy-ups: a host from before the rename answers "unknown method" to the new name, so try `old` once. */
  async callRenamed<T>(method: string, old: string, body: unknown = {}, timeoutMs = 20_000): Promise<T> {
    try {
      return await this.call<T>(method, body, timeoutMs)
    } catch (error) {
      if (!isUnsupportedHost(error)) throw error
      return this.call<T>(old, body, timeoutMs)
    }
  }

  /** Catch-up since `since`, then live updates. */
  events(since: number, client: string, onEvent: (e: HostEvent) => void, onEnd: (error: HostError | null) => void) {
    const query = new URLSearchParams({ since: String(since), client })
    return this.transport.stream(`/events?${query}`, (line) => {
      const event = parseEvent(line)
      if (event) onEvent(event)
    }, onEnd)
  }

  /** Answering an incoming call (`id` from its event); the first device to answer wins, the others get an error. */
  callAccept(id: string) {
    return this.callHost('callAccept', { id })
  }

  callDecline(id: string) {
    return this.callHost('callDecline', { id })
  }

  /** The accepted call is live: the agent speaks first. */
  callGreet(id: string) {
    return this.callHost('callGreet', { id })
  }

  hello() {
    return this.call<Hello>('hello').then((h) => ({ ...h, backends: h.backends ?? [], screen: normalizeScreen(h.screen) ?? undefined, grantedAgents: parseGranted(h.grantedAgents) }))
  }

  async history(botId: string, beforeSeq: number, limit = 100): Promise<Entry[]> {
    return (await this.callHost('history', { botId, beforeSeq, limit })).entries.map(asEntry)
  }

  /** `folder`: where the thread works; absent from a host without place folders. */
  async thread(botId: string, rootId: string): Promise<{ entries: Entry[]; folder?: unknown; conversation: Conversation | null }> {
    const got = await this.callHost('thread', { botId, rootId })
    return { ...got, entries: got.entries.map(asEntry), conversation: parseConversation(got.conversation) }
  }

  /** The room conversation of a group's main lane that opened last; null when it never had one or the host is from before. */
  async conversationOf(botId: string): Promise<Conversation | null> {
    return parseConversation((await this.callHost('history', { botId, beforeSeq: Number.MAX_SAFE_INTEGER, limit: 1 })).conversation)
  }

  async botConversation(botId: string, peerId: string) {
    return (await this.call<{ entries: Entry[] }>('botConversation', { botId, peerId })).entries
  }

  /** `pasted`: what the user pasted rather than typed, which memory never takes as their own words. */
  async send(botId: string, text: string, clientNonce: string, threadId: string | null, attachments: string[] | null, pasted: string[] = [], newTask = false, place: StartingFolder | null = null, via: 'call' | null = null, budget: number | null = null, engine: QuickEngine | null = null, stay: number | null = null, from: SendFrom | null = null, followUp?: { queueOnly: true } | { steerEntryId: string }) {
    try {
      return asEntry((await this.callHost('send', { ...followUp, botId, text, clientNonce, threadId, attachments, ...(stay !== null ? { stay } : {}), ...(from ? { from } : {}), ...(pasted.length ? { pasted } : {}), ...(newTask ? { newTask } : {}), ...(place ?? {}), ...(via ? { via } : {}), ...(budget !== null ? { budget: clampTurns(budget) } : {}), ...(engine ?? {}) })).entry)
    } catch (e) {
      throw typedWriterError(e)
    }
  }

  /** A page of a topic's room (every thread of it, aside lines too), oldest first; the owner's. */
  async topicEntries(topicId: string, before: number | null = null, limit: number | null = null) {
    return (await this.callHost('topicEntries', { topicId, ...(before !== null ? { before } : {}), ...(limit !== null ? { limit } : {}) })).entries.map(asEntry)
  }

  /** The owner's Work: every topic with its title, agents and PRs. Here it names topics and fills a room's strip. */
  workItems() {
    return this.callHost('workItems', {})
  }

  /** A page of the owner's Feed, newest first; `before` is the previous page's `next`. Owner only; a host from before it answers "unknown method". */
  feed(params: FeedParams = {}) {
    return this.callHost('feed', params)
  }

  /** Hides a post from the Feed (or brings it back with `hidden: false`). Owner only. */
  hidePost(params: HidePostParams) {
    return this.callHost('hidePost', params)
  }

  /** The files of the owner's projects, or of one. Owner only; a host from before it answers "unknown method". */
  projectFiles(params: ProjectFilesParams) {
    return this.callHost('projectFiles', params)
  }

  /** A chunk of a file `projectFiles` lists. Owner only. */
  projectFileRead(project: string, id: string, offset: number) {
    return this.callHost('projectFileRead', { project, id, offset })
  }

  /** A project's page, drawn from sections of blocks (owner only; a host from before it answers "unknown method"). */
  projectPage(project: string) {
    return this.callHost('projectPage', { project })
  }

  /** A new task in `botId`'s chat that belongs to `project` (the project page's dock). */
  async sendInProject(botId: string, text: string, project: string) {
    return asEntry((await this.callHost('send', { botId, text, clientNonce: crypto.randomUUID(), newTask: true, project })).entry)
  }

  /** Keeps a quick chat (a thread of the built-in scratch agent) as a real agent. Owner only; a refusal throws the host's own text. */
  keepScratchThread(botId: string, threadId: string, name: string) {
    return this.call<{ agent: string; botId: string | null }>('keepScratchThread', { botId, threadId, name }, 240_000)
  }

  /** Takes a thread over from the terminal that holds it; the host ends an idle terminal. Owner only. Throws `ThreadWriterError` (`terminalBusy`) while it works. */
  async takeOverThread(botId: string, threadId: string): Promise<TakeOverResult> {
    try {
      return await this.call<TakeOverResult>('takeOverThread', { botId, threadId }, 30_000)
    } catch (e) {
      throw typedWriterError(e)
    }
  }

  /** Ends the old run holding a card's session so its approved resume can go on. Owner only (a member gets 403); nothing live is `stopped: null`. */
  stopHolder(session: string) {
    return this.call<StopHolderResult>('stopHolder', { session }, 20_000)
  }

  /** Kith's project registry; without Kith the host answers `projects: []` and an `error` line. */
  projects(refresh = false) {
    return this.call<{ projects: ProjectInfo[]; error?: string }>('projects', refresh ? { refresh: true } : {}, 30_000)
  }

  /** A Kith bot's details from `kith <agent> --info-json`; `refresh` runs kith now instead of taking the host's 30 s copy. A host before this call answers 404. */
  async kithInfo(botId: string, refresh = false): Promise<KithInfoResult> {
    return parseKithInfoResult(await this.callHost('kithInfo', { botId, ...(refresh ? { refresh: true } : {}) }, 60_000))
  }

  /** Writes an hq bot's permission mode through to hq (`kith <agent> set permission`) and returns hq's info read back. */
  async kithSetPermission(botId: string, mode: string): Promise<KithInfoResult> {
    return parseKithInfoResult(await this.call('kithSetPermission', { botId, mode }, 60_000))
  }

  /** Writes an hq bot's call model through to hq (`kith <agent> set call-model`): a model, `own` or `default`. Returns hq's info read back. */
  async kithSetCallModel(botId: string, model: string): Promise<KithInfoResult> {
    return parseKithInfoResult(await this.call('kithSetCallModel', { botId, model }, 60_000))
  }

  /** Writes a kith agent's own model, effort or harness (`kith <agent> set …`; `default` forgets it; `model` rides a harness change). Returns kith's info read back. */
  async kithSetSetting(botId: string, setting: 'model' | 'effort' | 'harness', value: string, model?: string): Promise<KithInfoResult> {
    return parseKithInfoResult(await this.call('kithSetSetting', { botId, setting, value, ...(model ? { model } : {}) }, 60_000))
  }

  /** The engines table as `kith engines --json` prints it (owner only). A kith that can't run answers with its own error. */
  async kithEngines(): Promise<unknown> {
    return this.call('kithEngines', {}, 60_000)
  }

  /** Makes a kith agent (`kith new --json`; owner only). A refusal throws the host's own words. `bot` is null while the roster lags or its engine isn't one the host runs. */
  async newKithAgent(params: Record<string, string>): Promise<NewAgentResult<Bot>> {
    return parseNewAgentResult<Bot>(await this.call('newKithAgent', params, 240_000))
  }

  /** Whether the kernel can run (`refresh` asks again now instead of taking the host's short-lived answer). A host before this call answers 404. */
  async kernelStatus(refresh = false): Promise<KernelStatus> {
    return parseKernelStatus(await this.call('kernelStatus', refresh ? { refresh: true } : {}, 30_000))
  }

  /** A Schedule card's button on a kith job (owner only): kith-sched does it, and the answer is the agent's info read back. */
  async kithSchedule(botId: string, id: string, op: 'pause' | 'resume' | 'run' | 'remove'): Promise<KithInfoResult> {
    return parseKithInfoResult(await this.call('kithSchedule', { botId, id, op }, 60_000))
  }

  /** Every agent's routines (Kith schedules); `refresh` reads kith now instead of taking the host's short-lived copy. A host before this call answers 404. */
  async kithSchedules(refresh = false): Promise<KithRoutineListing> {
    return parseKithRoutineListing(await this.call('kithSchedules', refresh ? { refresh: true } : {}, 60_000))
  }

  /** A routine's button (pause, resume, run, remove), answered as its job read back; a refusal comes as `error`. */
  async kithRoutine(botId: string, id: string, op: 'pause' | 'resume' | 'run' | 'remove'): Promise<KithRoutineResult> {
    return parseKithRoutineResult(await this.call('kithSchedule', { botId, id, op }, 60_000), id, botId)
  }

  /** Makes or replaces a routine: exactly one of `cron` or `draft` (the schedule form's values). A refusal comes as `error`. */
  async kithScheduleSave(params: KithScheduleSave): Promise<KithRoutineResult> {
    return parseKithRoutineResult(await this.call('kithScheduleSave', params, 60_000), params.id ?? '', params.botId)
  }

  /** A routine's recent runs, newest first. */
  async kithScheduleRuns(botId: string, id: string, limit = 5): Promise<KithRoutineRun[]> {
    return parseKithRoutineRuns(await this.call('kithScheduleRuns', { botId, id, limit }, 60_000))
  }

  // Connectors, skills and shared bots on a kith agent (owner only): each is one `kith … --json` line, answered as printed.
  // A refused line throws with the CLI's own error text.
  /** A kith agent's connectors and skills; `only` reads one half. A half that failed comes with its `…Error`. */
  async kithTools(botId: string, only?: 'connectors' | 'skills'): Promise<KithTools> {
    return parseTools(await this.call('kithTools', { botId, ...(only ? { only } : {}) }, 90_000))
  }

  /** Lets the agent use a connector installed on this computer (`kith <agent> connect`). */
  kithConnect(botId: string, connector: string) {
    return this.call('kithConnect', { botId, connector }, 60_000)
  }

  kithDisconnect(botId: string, connector: string) {
    return this.call('kithDisconnect', { botId, connector }, 60_000)
  }

  /** Links a skill from anthropics/skills (or another GitHub link) to the agent (`kith <agent> skill add`). */
  kithSkillAdd(botId: string, skill: string) {
    return this.call('kithSkillAdd', { botId, skill }, 150_000)
  }

  kithSkillRemove(botId: string, skill: string) {
    return this.call('kithSkillRemove', { botId, skill }, 90_000)
  }

  /** The connectors this computer can connect, with the agents that have each (`kith connectors --json`). */
  async kithConnectorsAvailable(): Promise<AvailableConnector[]> {
    return parseAvailable(await this.call('kithConnectorsAvailable', {}, 60_000))
  }

  /** The anthropics/skills catalog (`kith skills available --json`). */
  async kithSkillsAvailable(refresh = false): Promise<{ name: string; description: string }[]> {
    const rows = await this.call<{ name?: string; description?: string }[]>('kithSkillsAvailable', refresh ? { refresh: true } : {}, 150_000)
    return (Array.isArray(rows) ? rows : []).filter((r) => r.name).map((r) => ({ name: r.name!, description: r.description ?? '' }))
  }

  /** Shared bots (`kith market [words] [--new] --json`). */
  async kithMarket(query = '', fresh = false): Promise<MarketBot[]> {
    return parseMarket(await this.call('kithMarket', { query, ...(fresh ? { new: true } : {}) }, 90_000))
  }

  /** What installing a shared bot would do here, before anything is kept. */
  async kithInstallPreview(link: string): Promise<InstallPreview> {
    return parsePreview(await this.call('kithInstallPreview', { link }, 150_000))
  }

  /** Installs a shared bot (`--as` when its name is taken); the host's roster picks the new agent up on its own. */
  kithInstall(link: string, as: string | null) {
    return this.call<{ ok: boolean; name: string }>('kithInstall', { link, ...(as ? { as } : {}) }, 300_000)
  }

  /** The backup chain: global order, per-agent orders and each entry's state. A host before this call answers 404. */
  async backups(): Promise<Backups> {
    return parseBackups(await this.call('backups', {}, 90_000))
  }

  /** Replaces a whole order: `agent` null is the global one; `chain` null drops the agent's own order. Answers like `backups`. */
  async backupsSet(agent: string | null, chain: string[] | null): Promise<Backups> {
    return parseBackups(await this.call('backupsSet', { agent, chain }, 90_000))
  }

  /** Chooses the main account (`kith account use`): `agent` null is the computer's; `account` null goes back to the default (the computer's for an agent, each harness's login for the computer). Answers like `backups`. */
  async accountSet(agent: string | null, account: string | null): Promise<Backups> {
    return parseBackups(await this.call('accountSet', { agent, account }, 90_000))
  }

  /** The managed account set: every account, the policy, and each agent's view. Owner only; a host before it answers "unknown method". */
  async accounts(): Promise<Accounts> {
    return parseAccounts(await this.call('accounts', {}, 90_000))
  }

  /** The whole list of the global set (`agent` null), or of one agent's own list; `ids` null drops the agent's list. Every write below answers like `accounts`. */
  async accountsSet(agent: string | null, ids: string[] | null): Promise<Accounts> {
    const body = agent === null ? { ids: ids ?? [] } : ids === null ? { agent, reset: true } : { agent, ids }
    return parseAccounts(await this.call('accountsSet', body, 90_000))
  }

  async accountPolicy(policy: Policy): Promise<Accounts> {
    return parseAccounts(await this.call('accountPolicy', { policy }, 90_000))
  }

  async accountPin(agent: string, id: string, only: boolean): Promise<Accounts> {
    return parseAccounts(await this.call('accountPin', { agent, id, only }, 90_000))
  }

  async accountUnpin(agent: string): Promise<Accounts> {
    return parseAccounts(await this.call('accountUnpin', { agent }, 90_000))
  }

  /** `agent` null is the global setting; `reset` (an agent only) makes it follow the global one again. */
  async accountCrossHarness(agent: string | null, value: 'on' | 'off' | 'reset'): Promise<Accounts> {
    return parseAccounts(await this.call('accountCrossHarness', agent === null ? { value } : { agent, value }, 90_000))
  }

  /** "It's back": clears an account that is marked out. */
  async accountClear(id: string): Promise<Accounts> {
    return parseAccounts(await this.call('accountClear', { id }, 90_000))
  }

  /** Makes a login folder and starts its login in a terminal on the computer. A new Claude account answers with a warning until `yes`. */
  async accountAdd(harness: string, name: string, yes: boolean, cols: number, rows: number): Promise<AccountAdd> {
    return parseAccountAdd(await this.call('accountAdd', { harness, name, yes, cols, rows }, 90_000))
  }

  /** Deletes an extra login (the app has confirmed). */
  async accountRemove(id: string): Promise<Accounts> {
    return parseAccounts(await this.call('accountRemove', { id }, 90_000))
  }

  /** The grants ledger: every lasting grant for anyone but the owner, of one agent and/or one person. Owner only: a member gets 403; a host before it 404. */
  async accessLedger(filter: { agent?: string; person?: string }): Promise<AccessGrant[]> {
    return parseAccessLedger(await this.call('accessLedger', filter, 30_000))
  }

  /** Lets everyone `agent` is shared with connect to `host` from their next run. Owner only; a host before it: 404. */
  async addGuestSite(agent: string, host: string): Promise<AccessGrant | null> {
    return parseAddedSite(await this.call('addGuestSite', { agent, host }, 30_000))
  }

  /** Takes one ledger entry away by its key, so that person's next run no longer gets it. */
  async removeGrant(g: Pick<AccessGrant, 'kind' | 'key'>): Promise<void> {
    await this.call('removeGrant', { kind: g.kind, key: g.key }, 30_000)
  }

  async kithMemorySearch(botId: string, query: string, limit = 30): Promise<KithSearchResult> {
    return parseSearchResult(await this.call('kithMemorySearch', { botId, query, limit }, 30_000))
  }

  // An hq agent's memory as files (`kithMemory*`, serve/docs/bot-info.md): `shared` is the user layer, `name` the path inside the layer.
  async hqMemoryList(botId: string): Promise<HqMemoryList> {
    return parseMemoryList(await this.call('kithMemoryList', { botId }, 30_000))
  }

  async hqMemoryRead(botId: string, shared: boolean, name: string): Promise<HqMemoryRead> {
    return parseRead(await this.call('kithMemoryRead', { botId, shared, name }, 30_000))
  }

  async hqMemorySave(botId: string, shared: boolean, name: string, text: string): Promise<HqSaveResult> {
    return parseSave(await this.call('kithMemorySave', { botId, shared, name, text }, 30_000))
  }

  async hqMemoryHistory(botId: string, shared: boolean, name: string, limit = 50): Promise<HqMemoryVersion[]> {
    return parseHistory(await this.call('kithMemoryHistory', { botId, shared, name, limit }, 30_000))
  }

  async hqMemoryDiff(botId: string, shared: boolean, name: string, from: number | null, to: number): Promise<HqMemoryDiff> {
    return parseDiff(await this.call('kithMemoryDiff', { botId, shared, name, ...(from !== null ? { from } : {}), to }, 30_000))
  }

  async hqMemoryRestore(botId: string, shared: boolean, name: string, version: number): Promise<HqSaveResult> {
    return parseSave(await this.call('kithMemoryRestore', { botId, shared, name, version }, 30_000))
  }

  /** Owner only. The deletion is a version, so `hqMemoryRestore` brings the file back. */
  async hqMemoryDelete(botId: string, shared: boolean, name: string): Promise<void> {
    await this.call('kithMemoryDelete', { botId, shared, name }, 30_000)
  }

  /** Owner only: keeps a fact out of every agent's memory (`kith memory forget`). */
  async hqMemoryForget(botId: string, text: string): Promise<void> {
    await this.call('kithMemoryForget', { botId, text }, 30_000)
  }

  async hqTidyUps(botId: string, limit = 20): Promise<HqTidyUp[]> {
    return parseTidyUps(await this.callRenamed('kithMemoryTidyUps', 'kithMemoryDreams', { botId, limit }, 30_000))
  }

  async hqUndoTidy(botId: string, id: number): Promise<HqUndoResult> {
    return parseUndo(await this.callRenamed('kithMemoryUndoTidy', 'kithMemoryUndoDream', { botId, id }, 30_000))
  }

  // People an owner invited (serve/host/src/api/people.rs). A host before invites answers "unknown method".
  async people(): Promise<Person[]> {
    return (await this.listPeople()).people
  }

  async listPeople(): Promise<{ people: Person[]; ownerPhoto: string | null; ownerSky?: number | null }> {
    const raw = await this.call<{ ownerPhoto?: unknown; ownerSky?: unknown }>('people')
    return { people: parsePeople(raw), ownerPhoto: typeof raw?.ownerPhoto === 'string' ? raw.ownerPhoto : null, ownerSky: typeof raw?.ownerSky === 'number' ? raw.ownerSky : null }
  }

  async invites(): Promise<PendingInvite[]> {
    return parseInvites(await this.call('invites'))
  }

  /** `who` is an existing person's id, a new person's name, or nothing for someone new the host names when they join. */
  async createInvite(who: { personId: string } | { name: string } | Record<string, never>, agents: Record<string, Role>, rooms: string[] = []): Promise<CreatedInvite> {
    return parseCreatedInvite(await this.call('createInvite', { ...who, agents, ...(rooms.length ? { rooms } : {}) }, 60_000))
  }

  // People in group rooms (serve/host/src/api/room_people.rs). Owner: roomPeople, addRoomPerson, removeRoomPerson.
  // A host before rooms with people answers "unknown method".
  roomPeople(room: string) {
    return this.callHost('roomPeople', { room })
  }

  /** The host's refusal text is user-ready (an outside bot in the room, a missing grant); it is thrown as is. */
  addRoomPerson(room: string, person: string) {
    return this.callHost('addRoomPerson', { room, person }, 60_000)
  }

  removeRoomPerson(room: string, person: string) {
    return this.callHost('removeRoomPerson', { room, person }, 60_000)
  }

  // An invited person's side: the rooms they are in right now, and leaving one.
  async myRooms() {
    return (await this.callHost('myRooms', {})).rooms
  }

  /** The summary writes with a model: the host gives it 60 s, so this call waits a little longer than that (the default is 20 s). */
  catchUp(botId: string, after: number) {
    return this.callHost('catchUp', { botId, after }, 70_000)
  }

  leaveRoom(room: string) {
    return this.callHost('leaveRoom', { room })
  }

  /** The caller's own notifications for a group; `on` mutes it. */
  muteRoom(room: string, on: boolean) {
    return this.callHost('muteRoom', { room, on })
  }

  /** Someone new (design people-share 6): one agent at Can ask, no name, note, address or rooms. The host names them when they join. */
  async createSomeoneNewInvite(agent: string): Promise<CreatedInvite> {
    return parseCreatedInvite(await this.call('createInvite', { agents: { [agent]: 'ask' } }, 60_000))
  }

  /** Changes the name the owner sees for a person (owner only; a host before names has no such method). */
  setPersonName(person: string, name: string) {
    return this.callHost('setPersonName', { person, name }, 60_000)
  }

  /** Shares agents with a contact's account (owner only). The same `requestId` is the same share, so a retry sends the card once. */
  shareAgent(params: ShareAgentParams) {
    return this.callHost('shareAgent', params, 60_000)
  }

  /** A guest's own accounts (member): what is connected, which shared agents may use them, and where the owner's switch stands. Also finishes a completed sign-in. */
  myAccounts() {
    return this.callHost('myAccounts', {}, 30_000)
  }

  /** The Google sign-in page for one app; a second call replaces the open sign-in. */
  myAccountConnect(connector: string) {
    return this.callHost('myAccountConnect', { connector }, 30_000)
  }

  myAccountUse(agent: string, connector: string, on: boolean) {
    return this.callHost('myAccountUse', { agent, connector, on }, 30_000)
  }

  myAccountDisconnect(connector: string) {
    return this.callHost('myAccountDisconnect', { connector }, 30_000)
  }

  /** The owner's switches: each share and the apps the guest chose for it (never the guest's email). */
  guestAccounts(agent?: string, person?: string) {
    return this.callHost('guestAccounts', { agent: agent ?? null, person: person ?? null })
  }

  setGuestAccounts(agent: string, person: string, on: boolean) {
    return this.callHost('setGuestAccounts', { agent, person, on }, 30_000)
  }

  /** The owner's routines switch per share and how many routines each keeps. A failure means no switch, never an off one. */
  guestRoutines(agent?: string, person?: string) {
    return this.callHost('guestRoutines', { agent: agent ?? null, person: person ?? null })
  }

  setGuestRoutines(agent: string, person: string, on: boolean) {
    return this.callHost('setGuestRoutines', { agent, person, on }, 30_000)
  }

  /** Lifts the removal of a contact who is live again, by the account: the share's way back. `unrevokePerson` by person id is the old call. */
  liftRemoval(userId: string) {
    return this.call('unrevokePerson', { userId }, 60_000)
  }

  revokeInvite(inviteId: string) {
    return this.call('revokeInvite', { inviteId })
  }

  /** `projects` left out keeps the person's projects as they are. */
  setPersonAccess(personId: string, agents: Record<string, Role>, projects?: string[]) {
    return this.call('setPersonAccess', { personId, agents, projects }, 60_000)
  }

  revokePerson(personId: string) {
    return this.call('revokePerson', { personId }, 60_000)
  }

  unrevokePerson(personId: string) {
    return this.call('unrevokePerson', { personId }, 60_000)
  }

  async audit(since = 0, personId: string | null = null): Promise<AuditRow[]> {
    return parseAudit(await this.call('audit', { since, ...(personId ? { personId } : {}) }))
  }

  // What things cost at API prices and the monthly limits (serve/host/src/limits.rs). Owner only; an older host
  // answers "unknown method" and the Usage page shows the plan meter alone.
  async usageReport(period: Period): Promise<UsageReport> {
    return parseUsageReport(await this.call('usageReport', { period }, 60_000))
  }

  async agentUsage(agent: string, period: Period = 'month'): Promise<AgentUsage> {
    return parseAgentUsage(await this.call('agentUsage', { agent, period }, 60_000))
  }

  /** `limit` dollars a month, null for none; `at` what happens there. Answers the agent's view. */
  async setAgentLimit(agent: string, limit: number | null, at: AtLimit): Promise<AgentUsage> {
    return parseAgentUsage(await this.call('setAgentLimit', { agent, limit, at }, 60_000))
  }

  /** One person's monthly limit over all their agents; budget null for none. An older host answers "unknown method". */
  async personLimit(personId: string): Promise<PersonCap> {
    return parsePersonCap(await this.call('personLimit', { personId }, 60_000))
  }

  /** `budget` dollars a month, null for no limit. Answers the person's limit. */
  async setPersonLimit(personId: string, budget: number | null): Promise<PersonCap> {
    return parsePersonCap(await this.call('setPersonLimit', { personId, budget }, 60_000))
  }

  async agentPeople(agent: string): Promise<AgentPeople> {
    return parseAgentPeople(await this.call('agentPeople', { agent }, 60_000))
  }

  /** A person's budget on one agent, dollars a month; null for none. */
  async setPersonBudget(agent: string, person: string, budget: number | null): Promise<AgentPeople> {
    return parseAgentPeople(await this.call('setPersonBudget', { agent, person, budget }, 60_000))
  }

  /** The owner's bots together: their monthly cap on every agent (null for none) and this month's spend. */
  async botsCap(): Promise<BotsCap> {
    return parseBotsCap(await this.call('botsCap', {}, 60_000))
  }

  async setBotsCap(cap: number | null): Promise<BotsCap> {
    return parseBotsCap(await this.call('setBotsCap', { cap }, 60_000))
  }

  /** The first call of an invited device: shows the invite token from the link. Until it works the Mac refuses everything else. */
  proveInvite(inviteId: string, token: string) {
    return this.callHost('proveInvite', { inviteId, token })
  }

  /** An invited person's own chat with a granted agent. */
  startChat(agent: string) {
    return this.call<{ bot: Bot }>('startChat', { agent }, 60_000)
  }

  // Service keys (docs/reference/keys.md). Owner only. No call here ever returns a value.
  /** Saves a typed key to the Keychain. `values` is sent once and kept nowhere: not logged, not stored, not replayed. */
  provideSecret(entryId: string, account: string, values: Record<string, string>): Promise<{ saved: { service: string; vars: string[]; profile: string }; resumed: boolean }> {
    return this.call('provideSecret', { entryId, account, values }, 30_000)
  }

  async listKeys(): Promise<KeyRow[]> {
    return parseKeys(await this.call('listKeys', {}))
  }

  revokeKey(agent: string, service: string, profile: string) {
    return this.call<{ ok: boolean }>('revokeKey', { agent, service, profile })
  }

  /** Gives the agent a saved key (the same `grantKey` the iPhone's Give it a key uses). Owner only. */
  grantKey(agent: string, service: string, profile: string) {
    return this.call<{ ok: boolean }>('grantKey', { agent, service, profile }, 30_000)
  }

  /** Opens a Key card for `grant` in its chat (`kith keys add`); the value is typed into that card, never sent here. Owner only. */
  openKeyCard(service: string, profile: string, grant: string) {
    return this.call<{ ok: boolean }>('openKeyCard', { service, profile, grant }, 30_000)
  }

  // What "Always allow" remembered for an agent in auto mode (serve/host/src/cards/autoallow.rs). Owner only. A removed rule is gone at the agent's next run.
  async allowedRules(agent: string): Promise<AllowedList> {
    return parseAllowed(await this.call('allowedRules', { agent }))
  }

  removeAllowedRule(agent: string, id: string) {
    return this.call<{ ok: boolean }>('removeAllowedRule', { agent, id })
  }

  // Ends a This session grant from an auto-mode card (Remove on the card or a tool row). Owner only; the next repeat asks again.
  removeSessionGrant(id: string) {
    return this.call<{ ok: boolean }>('removeSessionGrant', { id })
  }

  // Bots from outside (serve/host/src/api/botguests.rs). A host before them answers "unknown method".
  /** Makes a bot and its invite; `botId` makes a fresh invite for a bot you already have. `share` is secret: show it, never keep it. */
  async createBotInvite(input: { name: string; provider: BotProvider; agents: string[]; botId?: string }): Promise<CreatedBotInvite> {
    return parseCreatedBotInvite(await this.callHost('createBotInvite', input, 60_000))
  }

  /** Every bot, with its conversations. The computer's owner only. */
  async bots(): Promise<BotGuest[]> {
    return parseBotGuests(await this.call('bots'))
  }

  /** The caller's own bots, ended ones too. */
  async myBots(): Promise<BotGuest[]> {
    return parseBotGuests(await this.callHost('myBots', {}))
  }

  /** The computer's owner only. `alwaysForOwner` also lets this person's later bots in without asking. */
  decideBot(botId: string, decision: 'allow' | 'deny', alwaysForOwner = false) {
    return this.call('decideBot', { botId, decision, ...(alwaysForOwner ? { alwaysForOwner: true } : {}) })
  }

  setAutoAllowBots(personId: string, on: boolean) {
    return this.call('setAutoAllowBots', { personId, on })
  }

  revokeBot(botId: string) {
    return this.callHost('revokeBot', { botId })
  }

  async recentFolders() {
    return (await this.call<{ folders: RecentFolder[] }>('recentFolders')).folders
  }

  async registerProject(id: string, path: string) {
    return (await this.call<{ project: ProjectInfo }>('registerProject', { id, path }, 30_000)).project
  }

  /** `threadId` is the thread's root message; `chat` a group's id (a member's lane). */
  setPlaceFolder(botId: string, selection: PlaceSelection, place: { threadId?: string | null; chat?: string } = {}) {
    return this.call<{ folder: PlaceFolder }>('setPlaceFolder', { botId, ...(place.threadId ? { threadId: place.threadId } : {}), ...(place.chat ? { chat: place.chat } : {}), ...selection }, 30_000)
  }

  /** A room's project (`{ project }`), or `{ clear: true }` for each agent's own folder; owner only. Answers the room's `project` (null: none picked). */
  setRoomProject(room: string, selection: { project: string } | { clear: true }) {
    return this.call<{ room: string; project: string | null }>('setRoomProject', { room, ...selection }, 30_000)
  }

  /** Bytes per `upload` call: base64 of it stays well under the channel's 1 MiB message. */
  static uploadChunk = 384 * 1024

  async upload(botId: string, uploadId: string, name: string, data: Uint8Array) {
    let offset = 0
    do {
      const end = Math.min(offset + HostClient.uploadChunk, data.length)
      await this.callHost('upload', { botId, uploadId, name, data: toBase64(data.subarray(offset, end)), offset, done: end === data.length }, 60_000)
      offset = end
    } while (offset < data.length)
  }

  async readUpload(botId: string, uploadId: string) {
    const parts: Uint8Array[] = []
    let size = 0
    for (;;) {
      const res = await this.callHost('readUpload', { botId, uploadId, offset: size }, 60_000)
      const chunk = fromBase64(res.data)
      if (!chunk.length) break
      parts.push(chunk)
      size += chunk.length
      if (size >= res.size) break
    }
    const out = new Uint8Array(size)
    let at = 0
    for (const p of parts) {
      out.set(p, at)
      at += p.length
    }
    return out
  }
}

export function toBase64(bytes: Uint8Array) {
  let binary = ''
  for (let i = 0; i < bytes.length; i += 0x8000) binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000))
  return btoa(binary)
}

export function fromBase64(text: string) {
  const binary = atob(text)
  const out = new Uint8Array(binary.length)
  for (let i = 0; i < binary.length; i++) out[i] = binary.charCodeAt(i)
  return out
}
