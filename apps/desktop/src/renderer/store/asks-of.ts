import { buildAsks, type AsksModel } from '@shared/asks'
import { botGuestsFor } from './bot-guests-store'
import type { BotStore } from './bot-store'

/** What is waiting on the owner across these computers. The stores change in place, so callers build it on each render. */
export const asksOf = (stores: BotStore[]): AsksModel =>
  buildAsks(stores.map((store) => ({
    id: store.computer.id,
    hostName: store.hostName,
    trouble: store.isOffline ? 'unreachable' : store.shownConnection.kind === 'connecting' ? 'catchingUp' : null,
    bots: store.roster,
    entries: store.entries,
    guestPrompts: store.guestPrompts,
    botRequests: botGuestsFor(store).pending,
  })))
