import type { BotStore } from '../../store/bot-store'

/**
 * The last answer of each Usage read, kept per computer (one BotStore each) outside the views, so opening the page again
 * shows the old numbers at once while the fresh read runs, instead of a spinner.
 */
const caches = new WeakMap<object, Map<string, { value: unknown; latest: number }>>()

function slot(store: BotStore, key: string) {
  let m = caches.get(store)
  if (!m) caches.set(store, (m = new Map()))
  let e = m.get(key)
  if (!e) m.set(key, (e = { value: null, latest: 0 }))
  return e
}

export function cached<T>(store: BotStore, key: string): T | null {
  return (caches.get(store)?.get(key)?.value as T | undefined) ?? null
}

/** Call before a read starts; hand the ticket to `remember` so a slower, older read cannot overwrite a newer answer. */
export function begin(store: BotStore, key: string): number {
  return ++slot(store, key).latest
}

/** With a ticket: dropped unless it is still the newest. Without: a write by the owner, newest by definition. */
export function remember<T>(store: BotStore, key: string, value: T, ticket?: number): void {
  const e = slot(store, key)
  if (ticket !== undefined && ticket !== e.latest) return
  if (ticket === undefined) e.latest++
  e.value = value
}
