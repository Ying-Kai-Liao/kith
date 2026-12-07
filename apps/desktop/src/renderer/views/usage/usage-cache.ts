import type { BotStore } from '../../store/bot-store'

/**
 * The last answer of each Usage read, kept per computer (one BotStore each) outside the views, so opening the page again
 * shows the old numbers at once while the fresh read runs, instead of a spinner.
 */
const caches = new WeakMap<object, Map<string, unknown>>()

export function cached<T>(store: BotStore, key: string): T | null {
  return (caches.get(store)?.get(key) as T | undefined) ?? null
}

export function remember<T>(store: BotStore, key: string, value: T): void {
  let m = caches.get(store)
  if (!m) caches.set(store, (m = new Map()))
  m.set(key, value)
}
