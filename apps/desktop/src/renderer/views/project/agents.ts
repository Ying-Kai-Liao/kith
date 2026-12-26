import { avatarImage, DEFAULT_IMAGE } from '@shared/crew'
import { parseColor } from '../../../shared/living-bots'
import { FALLBACK_PAIR, pairOf, type Pair } from '../../components/kith/pair'
import type { Bot } from '@shared/models'
import type { Face } from '../../components/Avatar'
import type { BotStore } from '../../store/bot-store'

/** An agent by bot id, else by name, on the first computer that has it. */
export function findBot(stores: BotStore[], agent: string): { bot: Bot; store: BotStore } | undefined {
  for (const store of stores) {
    const bot = store.bots.get(agent) ?? [...store.bots.values()].find((b) => b.name === agent)
    if (bot) return { bot, store }
  }
  return undefined
}

export const faceOfBot = (bot: Bot): { face: Face; color: string } => ({ face: avatarImage(bot) ?? DEFAULT_IMAGE, color: bot.avatarColor })

/** What a block's `agent` resolves to: the face and colour of the agent the app knows by that id or name. */
export const resolver = (stores: BotStore[]) => (agent: string) => {
  const hit = findBot(stores, agent)
  return hit ? faceOfBot(hit.bot) : undefined
}

/** The original crew bodies' colours (the designer's work-polish): an agent with no palette pick is tinted by its body. */
const CREW_TINT: Record<string, string> = { builder: '#6f7df2', coder: '#2f9de8', designer: '#ef6aa6', image: '#e9894a', personal: '#3f7ce8' }

/** An agent's pair for Work and the project page: its palette pick, else its crew body's colour. `a` is the live dot. */
export function tintOf({ face, color }: { face: Face; color: string }): Pair {
  if (parseColor(color)) return pairOf(color)
  const own = typeof face === 'object' && face.kind === 'crew' ? CREW_TINT[face.name] : undefined
  return own ? { a: own, b: own } : { a: FALLBACK_PAIR.b, b: FALLBACK_PAIR.b }
}
