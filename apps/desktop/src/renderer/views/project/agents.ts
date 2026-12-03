import { avatarImage, DEFAULT_IMAGE } from '@shared/crew'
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
