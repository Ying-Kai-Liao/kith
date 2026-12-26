/** What New chat's model chip holds, and what the app remembers of it per computer. null is Default. */
import { isModelName, levelLabel } from './model-catalog.ts'

export interface ModelPick {
  engine: string
  model?: string
  /** The model's name when it was picked, so the chip reads right before any list loads. A typed id has none. */
  name?: string
  effort?: string
}

/** A model picked: the old effort stays only when the new model has that level. */
export function pickModel(previous: ModelPick | null, engine: string, model: { id: string; name?: string } | null, offered: string[], effort?: string): ModelPick {
  const level = effort ?? (previous?.effort && offered.includes(previous.effort) ? previous.effort : undefined)
  return { engine, ...(model ? { model: model.id, ...(model.name ? { name: model.name } : {}) } : {}), ...(level ? { effort: level } : {}) }
}

export function pickText(pick: ModelPick | null, engineName: string) {
  if (!pick) return null
  return {
    engine: engineName,
    model: pick.model ? (pick.name ?? pick.model) : undefined,
    effort: pick.effort ? levelLabel(pick.effort) : undefined,
  }
}

export function chipTitle(pick: ModelPick | null, engineName: string): string {
  const t = pickText(pick, engineName)
  return t ? [t.engine, t.model, t.effort].filter(Boolean).join(' · ') : 'Default model'
}

export function chipAria(pick: ModelPick | null, engineName: string): string {
  const t = pickText(pick, engineName)
  return `Model: ${t ? [t.engine, t.model, t.effort && `${t.effort} effort`].filter(Boolean).join(', ') : 'default'}. Change`
}

/** A remembered pick, or null for Default and for anything that isn't one (old or broken stored text). */
export function parsePick(stored: string | null): ModelPick | null {
  try {
    const v = JSON.parse(stored ?? 'null') as Record<string, unknown> | null
    if (typeof v !== 'object' || v === null || typeof v.engine !== 'string' || !/^[a-z0-9][a-z0-9_-]*$/.test(v.engine)) return null
    const model = typeof v.model === 'string' && isModelName(v.model) ? v.model : undefined
    return {
      engine: v.engine,
      ...(model ? { model } : {}),
      ...(model && typeof v.name === 'string' && v.name ? { name: v.name } : {}),
      ...(typeof v.effort === 'string' && /^[A-Za-z0-9][A-Za-z0-9_-]*$/.test(v.effort) && v.effort !== 'default' ? { effort: v.effort } : {}),
    }
  } catch {
    return null
  }
}

/** The pick as it can be used: Default when its engine is gone or signed out. Unknown engines (not listed yet) keep it. */
export function usablePick(pick: ModelPick | null, engines: readonly { id: string }[] | null, signedOut: (engine: string) => boolean): ModelPick | null {
  if (!pick || signedOut(pick.engine)) return null
  return engines && !engines.some((e) => e.id === pick.engine) ? null : pick
}

/** The name of an engine's logo: its ACP registry id from the host's `backends` (`kith engines` has none), else its id. */
export function engineLogo(backends: readonly { id: string; registry?: string | null }[], engine: string): string {
  return backends.find((b) => b.id === engine)?.registry ?? engine
}
