/**
 * The engines and model lists of one computer for the model picker: cached, shown at once and refreshed quietly. One
 * instance per computer, so one computer's list can never land under another's, and a load in flight is never doubled.
 */
import { parseCatalog, type Catalog } from './model-catalog.ts'
import { parseQuickEngines, type QuickEngineOption } from './quick-chat.ts'

export interface ModelSource {
  engines(): Promise<unknown>
  models(engine: string): Promise<unknown>
  /** True only when the computer says for certain the engine is signed out. */
  signedOut(engine: string): Promise<boolean>
}

export interface ListState {
  catalog: Catalog | null
  loading: boolean
  error: string | null
  signedOut: boolean
}

export interface ListsSnapshot {
  /** Installed engines that can chat; null until the computer (or the cache) has said. */
  engines: QuickEngineOption[] | null
  enginesError: string | null
  lists: Readonly<Record<string, ListState>>
}

export type Stored = Pick<Storage, 'getItem' | 'setItem'>

const EMPTY: ListState = { catalog: null, loading: false, error: null, signedOut: false }
const reason = (e: unknown) => (e instanceof Error ? e.message : String(e))

export class ModelLists {
  private snapshot: ListsSnapshot = { engines: null, enginesError: null, lists: {} }
  private listeners = new Set<() => void>()
  private inFlight = new Map<string, Promise<void>>()
  private queue: Promise<void> = Promise.resolve()

  constructor(
    private computer: string,
    private source: ModelSource,
    private storage: Stored,
  ) {
    const engines = this.cached('engines', (raw) => parseQuickEngines(raw).filter((e) => e.id))
    if (engines) {
      const lists: Record<string, ListState> = {}
      for (const e of engines) {
        const catalog = this.cached(`models.${e.id}`, parseCatalog)
        if (catalog) lists[e.id] = { ...EMPTY, catalog }
      }
      this.snapshot = { engines, enginesError: null, lists }
    }
  }

  /** The newest source (a reconnect makes a new client). */
  use(source: ModelSource) {
    this.source = source
  }

  get = () => this.snapshot

  subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => void this.listeners.delete(listener)
  }

  /** What may be shown and picked: a signed-out engine offers no model, its cached list included. */
  list(engine: string): ListState {
    const state = this.stored(engine)
    return state.signedOut ? { ...state, catalog: null } : state
  }

  private stored(engine: string): ListState {
    return this.snapshot.lists[engine] ?? EMPTY
  }

  loadEngines(): Promise<void> {
    return this.once('engines', async () => {
      try {
        const raw = await this.source.engines()
        const engines = parseQuickEngines(raw).filter((e) => e.id)
        this.keep('engines', raw)
        this.set({ engines, enginesError: null })
      } catch (e) {
        this.set({ enginesError: reason(e) })
      }
    })
  }

  load(engine: string): Promise<void> {
    return this.once(`models.${engine}`, async () => {
      this.setList(engine, { loading: true, error: null })
      try {
        const raw = await this.source.models(engine)
        const catalog = parseCatalog(raw)
        this.keep(`models.${engine}`, raw)
        this.setList(engine, { catalog, loading: false, error: null, signedOut: false })
      } catch (e) {
        const signedOut = await this.source.signedOut(engine).catch(() => false)
        this.setList(engine, { loading: false, error: reason(e), signedOut })
      }
    })
  }

  /** A search's loads: engines with no list yet, one at a time (each starts an agent on the computer). */
  loadMissing(engines: readonly string[]) {
    for (const engine of engines) {
      this.queue = this.queue.then(() => {
        const { catalog, error } = this.list(engine)
        return catalog || error ? undefined : this.load(engine)
      })
    }
    return this.queue
  }

  private once(key: string, run: () => Promise<void>): Promise<void> {
    let running = this.inFlight.get(key)
    if (!running) {
      running = run().finally(() => this.inFlight.delete(key))
      this.inFlight.set(key, running)
    }
    return running
  }

  private set(patch: Partial<ListsSnapshot>) {
    this.snapshot = { ...this.snapshot, ...patch }
    for (const listener of this.listeners) listener()
  }

  private setList(engine: string, patch: Partial<ListState>) {
    this.set({ lists: { ...this.snapshot.lists, [engine]: { ...this.stored(engine), ...patch } } })
  }

  private cached<T>(key: string, parse: (raw: unknown) => T): T | null {
    try {
      const stored = this.storage.getItem(`kith.modelPicker.${this.computer}.${key}`)
      return stored ? parse(JSON.parse(stored)) : null
    } catch {
      return null
    }
  }

  private keep(key: string, raw: unknown) {
    try {
      this.storage.setItem(`kith.modelPicker.${this.computer}.${key}`, JSON.stringify(raw))
    } catch {
      // A full storage only costs the next open its cached list.
    }
  }
}
