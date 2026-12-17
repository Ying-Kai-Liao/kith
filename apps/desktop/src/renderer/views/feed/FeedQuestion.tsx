import { avatarImage, DEFAULT_IMAGE } from '@shared/crew'
import type { Entry } from '@shared/models'
import { isTask, taskTitle } from '@shared/tasks'
import { BotAvatar } from '../../components/kith'
import { useModel } from '../../lib/observable'
import type { BotStore } from '../../store/bot-store'
import { ago } from './feed-model'

/**
 * An agent's question as a "Your turn" post: face, name, its task and time, the question in bold, its own answers as
 * buttons (the first filled). An answer is the store's `respond`, the same call the chat's card makes, so the chat
 * and the Feed show one state.
 */
export function FeedQuestion({ store, entry }: { store: BotStore; entry: Entry }) {
  useModel(store)
  const bot = store.bots.get(entry.data.author ?? entry.botId)
  const name = bot?.name ?? entry.data.agent ?? 'The agent'
  const root = entry.threadId ? store.entries.get(entry.botId)?.find((e) => e.id === entry.threadId) : undefined
  const topic = root && isTask(root) ? taskTitle(root) : null
  const answering = store.answering.get(entry.id) ?? null
  const pending = entry.data.status === 'pending'
  return (
    <article className="fd-card fd-question" aria-label={`${name} asks: ${entry.data.title ?? ''}`}>
      <div className="fd-face">
        {bot ? <BotAvatar face={avatarImage(bot) ?? DEFAULT_IMAGE} color={bot.avatarColor} id={bot.id} size={36} animated={false} /> : <span className="fd-face-letter" aria-hidden>{name.slice(0, 1).toUpperCase()}</span>}
      </div>
      <div className="fd-body">
        <div className="fd-head">
          <b>{name}</b>
          {topic ? <span className="fd-topic">{topic}</span> : null}
          <span className="fd-time">{topic ? '· ' : ''}{ago(entry.createdAt)}</span>
          <span className="fd-tag">Your turn</span>
        </div>
        <h3 className="fd-title">{entry.data.title}</h3>
        {pending ? (
          <div className="fd-answers">
            {(entry.data.options ?? []).map((o, i) => (
              <button key={o.optionId} type="button" className={`fd-answer${i === 0 ? ' primary' : ''}`} disabled={answering !== null} onClick={() => store.respond(entry, o.optionId)}>
                {o.name}
              </button>
            ))}
          </div>
        ) : null}
      </div>
    </article>
  )
}
