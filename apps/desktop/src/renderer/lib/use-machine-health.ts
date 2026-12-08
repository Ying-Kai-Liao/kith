import { useEffect, useState } from 'react'
import type { HostHealth } from '@shared/host-contract.gen'
import type { BotStore } from '../store/bot-store'
import { useModel } from './observable'

/** The last answer per computer, shared by the row (a minute) and the open sheet (5 s), so a failed call leaves what was shown. */
const last = new Map<string, { health: HostHealth; at: number }>()
const listeners = new Set<() => void>()

export const ROW_POLL_MS = 60_000
export const SHEET_POLL_MS = 5_000

/**
 * hostHealth of one computer, polled every `every` ms while mounted. Only for an owned Mac that is online: an offline,
 * unreachable or member-joined one is never called, and its old answer is not shown.
 */
export function useMachineHealth(store: BotStore | null | undefined, every: number): { health: HostHealth; at: number } | null {
  useModel(store ?? null)
  const [, bump] = useState(0)
  const id = store?.computer.id
  const reachable = !!store && store.isOwner && store.connection.kind === 'online'
  useEffect(() => {
    const on = () => bump((n) => n + 1)
    listeners.add(on)
    return () => void listeners.delete(on)
  }, [])
  useEffect(() => {
    if (!store || !id || !reachable) return
    let live = true
    const poll = async () => {
      try {
        const health = await store.client?.call<HostHealth>('hostHealth', {}, 15_000)
        if (!live || !health) return
        last.set(id, { health, at: Date.now() })
        listeners.forEach((l) => l())
      } catch {
        // A failed call keeps the row as it was.
      }
    }
    void poll()
    const timer = setInterval(() => void poll(), every)
    return () => {
      live = false
      clearInterval(timer)
    }
  }, [store, id, reachable, every])
  return reachable && id ? last.get(id) ?? null : null
}
