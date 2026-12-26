/**
 * One engine's `agentModels` answer as the New chat model picker shows it: models, providers, effort levels and search.
 * Only what the computer reported; nothing is filled in.
 */

export interface PickModel {
  id: string
  name: string
  description?: string
  /** The provider an id like `anthropic/…` names; undefined for a plain id. */
  provider?: string
  /** The model the engine's session starts on. */
  isDefault: boolean
  /** This model's own effort levels; null when the computer did not say, so the engine's levels are offered. */
  efforts: string[] | null
}

export interface Catalog {
  models: PickModel[]
  /** Every effort level the engine reported; empty: no effort control. */
  efforts: string[]
}

const record = (v: unknown): Record<string, unknown> => (typeof v === 'object' && v !== null ? (v as Record<string, unknown>) : {})
const list = (v: unknown): Record<string, unknown>[] => (Array.isArray(v) ? v.map(record) : [])
const word = (v: unknown) => (typeof v === 'string' && v.trim() ? v.trim() : undefined)
/** `default` in a level list is no pick, not a level. */
const levels = (values: unknown) => list(values).map((v) => word(v.id)).filter((id): id is string => !!id && id !== 'default')

export function parseCatalog(raw: unknown): Catalog {
  const answer = record(raw)
  if (!Array.isArray(answer.models)) throw new Error('The computer did not list any models.')
  // A host from before `effortLevels` can't launch an effort, so it gets no effort control at all.
  const efforts = Array.isArray(answer.effortLevels) ? levels(answer.effortLevels) : []
  const current = word(answer.currentModelId)
  const models: PickModel[] = []
  for (const m of list(answer.models)) {
    const id = word(m.id)
    if (!id || models.some((x) => x.id === id)) continue
    let name = word(m.name) ?? id
    const slash = id.indexOf('/')
    let provider = slash > 0 ? id.slice(0, slash) : undefined
    // Engines that name a model `Provider/Model` already say the provider's name.
    const cut = name.indexOf('/')
    if (provider && cut > 0 && cut < name.length - 1) {
      provider = name.slice(0, cut)
      name = name.slice(cut + 1)
    } else if (provider && name === id) name = id.slice(slash + 1)
    const options = list(m.options)
    const effort = options.find((o) => o.category === 'thought_level')
    const description = word(m.description)
    models.push({
      id,
      name,
      ...(description ? { description } : {}),
      ...(provider ? { provider } : {}),
      isDefault: id === current,
      // Options without an effort one: the computer described this model and it has none.
      efforts: !efforts.length ? [] : effort ? levels(effort.values) : options.length ? [] : null,
    })
  }
  return { models, efforts }
}

/** The levels to offer for `modelId` (undefined: the engine's default model). A typed id gets the engine's levels. */
export function levelsFor(catalog: Catalog, modelId: string | undefined): string[] {
  const model = modelId ? catalog.models.find((m) => m.id === modelId) : catalog.models.find((m) => m.isDefault)
  return model?.efforts ?? catalog.efforts
}

const LABELS: Record<string, string> = { low: 'Low', medium: 'Medium', high: 'High', xhigh: 'Extra high', max: 'Max' }

export function levelLabel(level: string): string {
  return LABELS[level] ?? level.charAt(0).toUpperCase() + level.slice(1)
}

/** The host's `model_name` rule (serve/host/src/agent/hq.rs): what may be offered as a typed model id. */
export function isModelName(text: string): boolean {
  return text.length <= 200 && /^[A-Za-z0-9][A-Za-z0-9_.:[\]/-]*$/.test(text) && !text.includes('..')
}

/** Models in their providers' order of first appearance; one unnamed group when no id carries a provider. */
export function byProvider(models: PickModel[]): { provider: string | null; models: PickModel[] }[] {
  const groups = new Map<string | null, PickModel[]>()
  for (const m of models) {
    const key = m.provider ?? null
    const group = groups.get(key)
    if (group) group.push(m)
    else groups.set(key, [m])
  }
  return [...groups].map(([provider, models]) => ({ provider, models }))
}

export interface Hit {
  model: PickModel
  /** The level a word of the search named, picked along with the model. */
  effort?: string
}

/** Every word must match the model's name, id or provider, or name one of its effort levels (`opus high`). */
export function searchModels(catalog: Catalog, query: string): Hit[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean)
  if (!words.length) return []
  const out: Hit[] = []
  for (const model of catalog.models) {
    const text = `${model.name}\n${model.id}\n${model.provider ?? ''}`.toLowerCase()
    let effort: string | undefined
    const all = words.every((w) => {
      if (text.includes(w)) return true
      const offered = model.efforts ?? catalog.efforts
      const level = offered.find((l) => l === w) ?? offered.find((l) => l.startsWith(w) || levelLabel(l).toLowerCase().startsWith(w))
      effort = level ?? effort
      return !!level
    })
    if (all) out.push({ model, ...(effort ? { effort } : {}) })
  }
  return out
}

/** `name` cut where the search's words match it, for the heavier weight on matched letters. */
export function matchSegments(name: string, query: string): { text: string; match: boolean }[] {
  const lower = name.toLowerCase()
  const marked = Array<boolean>(name.length).fill(false)
  for (const w of query.toLowerCase().split(/\s+/).filter(Boolean)) {
    const at = lower.indexOf(w)
    if (at >= 0) marked.fill(true, at, at + w.length)
  }
  const out: { text: string; match: boolean }[] = []
  for (let i = 0; i < name.length; i++) {
    const last = out[out.length - 1]
    if (last && last.match === marked[i]) last.text += name[i]
    else out.push({ text: name[i]!, match: marked[i]! })
  }
  return out
}
