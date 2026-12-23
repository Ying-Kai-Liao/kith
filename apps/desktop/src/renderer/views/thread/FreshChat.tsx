import { useState } from 'react'
import type { Bot } from '@shared/models'
import { BotAvatar } from '../../components/Avatar'
import { IconButton } from '../../components/Controls'
import { useStore } from '../../store/context'
import { Composer } from './Composer'
import { suggestedAgents } from './chat-intent'

export interface FreshDestination {
  agents: Bot[]
  pick: (id: string) => void
  sent: () => void
}

export function FreshChat({ preferred, close, create }: { preferred?: string; close: () => void; create: () => void }) {
  const store = useStore()
  const agents = suggestedAgents(store.roster)
  const [chosen, pick] = useState(preferred)
  const bot = agents.find((b) => b.id === chosen) ?? agents[0]
  return (
    <div className="fresh-chat" onKeyDown={(e) => {
      if (e.key === 'Escape' && !e.defaultPrevented && !e.nativeEvent.isComposing) close()
    }}>
      <div className="fresh-head drag">
        {bot && <BotAvatar bot={bot} size={25} animated={false} />}
        <strong>{bot?.name}</strong>
        <span>{bot ? '/ New chat' : 'New chat'}</span>
        <IconButton title="Close new chat" icon="xmark" className="no-drag" onClick={close} />
      </div>
      {bot ? <Composer key={bot.id} botId={bot.id} fresh={{ agents, pick, sent: () => { store.setSelection(bot.id); close() } }} /> : (
        <div className="fresh-intro"><h2>Meet your first agent</h2><button className="styled-button primary" onClick={create}>New agent</button></div>
      )}
    </div>
  )
}
