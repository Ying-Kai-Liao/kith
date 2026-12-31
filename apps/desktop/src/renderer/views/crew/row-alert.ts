// What a row says is new: a number, a dot or nothing, and whether the group is muted. Pure, so a node test covers it.

export interface RowAlertFacts {
  group: boolean
  unread: number
  /** The part of `unread` people wrote; absent on a host before it (and on rows that are no group). */
  unreadPeople: number | null | undefined
  /** Questions waiting on you in this chat. */
  waiting: number
  muted: boolean
}

export interface RowAlert {
  /** The number on the row; 0 draws none. */
  count: number
  /** Only an agent answered: a dot and no number. */
  dot: boolean
  bold: boolean
  muted: boolean
  /** What the marks say aloud; null when there is nothing to say. */
  label: string | null
}

const counted = (n: number, what: string) => `${n} ${what}${n === 1 ? '' : 's'}`

export function rowAlert({ group, unread, unreadPeople, waiting, muted }: RowAlertFacts): RowAlert {
  // An older host, or no group: what the row has always shown.
  if (!group || unreadPeople == null) {
    return { count: waiting, dot: waiting === 0 && unread > 0, bold: false, muted: false, label: waiting > 0 ? `${waiting} waiting` : unread > 0 ? 'Unread' : null }
  }
  const count = unreadPeople + waiting
  const dot = count === 0 && unread > 0
  const said = [
    muted ? 'notifications off' : null,
    unreadPeople > 0 ? counted(unreadPeople, 'new message') : null,
    waiting > 0 ? `${counted(waiting, 'question')} waiting` : null,
    dot ? 'Unread' : null,
  ].filter(Boolean)
  return { count, dot, bold: !muted && (count > 0 || dot), muted, label: said.join(', ') || null }
}
