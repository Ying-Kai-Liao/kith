import type { Bot } from '@shared/models'
import { BotAvatar } from '../../components/Avatar'
import { Icon } from '../../components/Icon'

const starters: [string, string, string][] = [
  ['bubble.left', 'Get up to speed', 'What should I know about this project? Summarize the essentials and any open questions.'],
  ['list.bullet', 'Plan a change', 'Help me plan the following change: '],
  ['person.2', 'Bring in a team', 'I’d like a team to help me with '],
]

export function isStarter(draft: string) {
  return starters.some(([, , text]) => text === draft)
}

export function ChatIntro({ bot, onStart }: { bot: Bot; onStart: (text: string) => void }) {
  return (
    <div className="fresh-intro">
      <BotAvatar bot={bot} size={76} />
      <h2>Chat with {bot.name}</h2>
      <p>{bot.description || 'Ask a question or start a task.'}</p>
      <div className="fresh-starters">
        {starters.map(([icon, label, text]) => (
          <button key={label} onClick={() => onStart(text)}>
            <Icon name={icon} size={16} /><span>{label}</span><Icon name="arrow.up.right" size={12} />
          </button>
        ))}
      </div>
    </div>
  )
}
