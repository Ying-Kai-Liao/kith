import type { Bot } from '@shared/models'
import { withoutLeadingId } from '../../shared/person-name.ts'
import { UNSENT_TEXT } from '../../shared/room-unsend.ts'

/**
 * The host's last-message preview with an unsent message named. The host previews a user message as "You: <text>" (or its
 * file names when it has no text), so a tombstone, which has neither, is the one that reads just "You:".
 */
export const lastMessageLine = (lastMessage: string | null | undefined): string | null => (lastMessage != null && /^You:\s*$/.test(lastMessage) ? UNSENT_TEXT : lastMessage == null ? null : withoutLeadingId(lastMessage))

/** What the row says when idle: the thread summary when the owner turned that on and the viewer may see one, else the last message. */
export function rowLine(bot: Pick<Bot, 'rowShowsSummary' | 'lastSummary' | 'lastMessage'>): string | null {
  const summary = bot.rowShowsSummary ? bot.lastSummary?.trim() : ''
  return summary || lastMessageLine(bot.lastMessage)
}
