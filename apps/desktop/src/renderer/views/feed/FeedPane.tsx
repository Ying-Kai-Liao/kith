import { useApp } from '../../store/context'
import type { BotStore } from '../../store/bot-store'
import { asksOf } from '../../store/asks-of'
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
  const open: OpenFeed = (target, entry) => {
    app.select(target)
    if (entry) jumpWhenShown(entry)
  }
  return <FeedView asks={asksOf(stores)} stores={stores} open={open} />
}
