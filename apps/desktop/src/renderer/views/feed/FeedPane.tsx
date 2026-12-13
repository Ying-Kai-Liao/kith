import { buildBoard } from '@shared/board'
import { useApp } from '../../store/context'
import type { BotStore } from '../../store/bot-store'
import { botGuestsFor } from '../../store/bot-guests-store'
import { jumpToEntry } from '../thread/FollowUpChip'
import { FeedView, type OpenFeed } from './FeedView'

/** A chat's messages can take a moment to show after it opens: try for about two seconds. */
function jumpWhenShown(id: string, tries = 14) {
  if (jumpToEntry(id) || tries <= 0) return
  setTimeout(() => jumpWhenShown(id, tries - 1), 150)
}

/** The Feed for the app: every computer's asks and the owned computers' posts. A post opens its chat and lands on its message. */
export function FeedPane() {
  const app = useApp()
  const stores = app.computers.map((c) => app.store(c.id)).filter((s): s is BotStore => !!s)
  // The stores change in place and re-render the window on every change, so the board is built on each render.
  const board = buildBoard(stores.map((store) => ({
    id: store.computer.id,
    hostName: store.hostName,
    trouble: store.isOffline ? 'unreachable' : store.shownConnection.kind === 'connecting' ? 'catchingUp' : null,
    bots: store.roster,
    entries: store.entries,
    guestPrompts: store.guestPrompts,
    botRequests: botGuestsFor(store).pending,
  })))
  const open: OpenFeed = (target, entry) => {
    app.select(target)
    if (entry) jumpWhenShown(entry)
  }
  return <FeedView board={board} stores={stores} open={open} />
}
