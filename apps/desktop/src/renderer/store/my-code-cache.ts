import type { MyCode } from '../../shared/cloud-contract.gen.ts'

/**
 * This account's own code, kept so the Add people sheet draws it at once. It only changes on Reset, so it is shown
 * first and refreshed behind. Keyed by account user id: another account never sees it. Persisted so a relaunch has it.
 */
const KEY = 'kith.myCode.v1'
const memory = new Map<string, MyCode>()
let loaded = false

const storage = (): Storage | null => {
  try {
    return globalThis.localStorage ?? null
  } catch {
    return null
  }
}

function load() {
  if (loaded) return
  loaded = true
  try {
    const raw = storage()?.getItem(KEY)
    const saved = raw ? (JSON.parse(raw) as Record<string, MyCode>) : {}
    for (const [id, v] of Object.entries(saved)) if (typeof v?.code === 'string' && typeof v?.link === 'string') memory.set(id, v)
  } catch {
    // An unreadable cache is an empty one.
  }
}

export function cachedMyCode(userId: string | null): MyCode | null {
  if (!userId) return null
  load()
  return memory.get(userId) ?? null
}

export function cacheMyCode(userId: string | null, code: MyCode) {
  if (!userId) return
  load()
  memory.set(userId, code)
  try {
    storage()?.setItem(KEY, JSON.stringify(Object.fromEntries(memory)))
  } catch {
    // Memory still has it for this run.
  }
}

/** Test hook: forget everything, including the persisted copy. */
export function clearMyCodeCache() {
  memory.clear()
  loaded = true
  try {
    storage()?.removeItem(KEY)
  } catch {
    // nothing to clear
  }
}
