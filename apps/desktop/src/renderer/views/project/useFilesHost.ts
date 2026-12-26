// The app's side of a file: which agent and computer it is, and opening it from there.
import { useApp } from '../../store/context'
import type { BotStore } from '../../store/bot-store'
import { faceOfBot } from './agents'
import type { FilesHost } from './FileBits'

export function useFilesHost(stores: BotStore[]): FilesHost {
  const app = useApp()
  const storeOf = (id: string) => stores.find((s) => s.computer.id === id)
  return {
    facts: (project, file) => {
      const store = storeOf(file.computerId)
      // The file's agent is a bot id of the computer that holds it.
      const bot = file.agent ? store?.bots.get(file.agent) : undefined
      return {
        who: bot ? { name: bot.name, ...faceOfBot(bot) } : undefined,
        computer: store?.hostName ?? 'the other Mac',
        here: !!store && store === app.local,
        opening: store?.projectFiles.opening(project, file.id),
      }
    },
    open: (project, file) => {
      const store = storeOf(file.computerId)
      void store?.projectFiles.open(project, file, store === app.local)
    },
  }
}
