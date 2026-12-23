import type { Bot } from '@shared/models'
import { BotAvatar } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import type { Intent } from './chat-intent'

const starters: [Intent, string, string, string][] = [
  ['Ask', 'bubble.left', 'Get up to speed', 'What should I know about this project? Summarize the essentials and any open questions.'],
  ['Plan', 'list.bullet', 'Plan a change', 'Help me plan the following change: '],
  ['Team', 'person.2', 'Bring in a team', 'I’d like a team to help me with '],
]

export function isStarter(draft: string) {
  return starters.some(([, , , text]) => text === draft)
}

export function ChatIntro({ bot, onStart }: { bot: Bot; onStart: (intent: Intent, text: string) => void }) {
  return (
    <div className="fresh-intro">
      <BotAvatar bot={bot} size={76} />
      <h2>Chat with {bot.name}</h2>
      <p>{bot.description || 'Ask a question, make a plan or propose a team.'}</p>
      <div className="fresh-starters">
        {starters.map(([mode, icon, label, text]) => (
          <button key={mode} onClick={() => onStart(mode, text)}>
            <Icon name={icon} size={16} /><span>{label}</span><Icon name="arrow.up.right" size={12} />
          </button>
        ))}
      </div>
    </div>
  )
}
