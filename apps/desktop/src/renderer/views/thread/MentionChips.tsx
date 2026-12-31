import { useState, type KeyboardEvent } from 'react'
import type { Bot } from '@shared/models'
import { BotAvatar } from '../../components/Avatar'
import { PersonFace } from '../../components/kith/PersonFace'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { useGroupFaces } from './people/people-chat'
import { mentionKey, type MentionChoice } from './mention-list'
import './mention-chips.css'

/** The highlight and keys of the list in a group with people; a list without people keeps to the mouse and Tab. */
export function useMentionKeys(draft: string, query: string, choices: readonly MentionChoice<Bot>[], keyed: boolean, pick: (choice: MentionChoice<Bot>) => void) {
  const [at, setAt] = useState({ draft: '', index: 0 })
  const [closed, setClosed] = useState<string | null>(null)
  const shown = closed === draft ? [] : choices
  const index = keyed && at.draft === draft ? Math.min(at.index, shown.length - 1) : keyed ? 0 : -1

  /** Handles a key in the field while the list is up; returns whether it did. */
  const onKey = (e: KeyboardEvent<HTMLTextAreaElement>, composing: boolean): boolean => {
    // A held Return that confirmed a composition repeats as an ordinary one.
    if (!keyed || composing || e.altKey || e.metaKey || e.ctrlKey || e.shiftKey || (e.repeat && e.key === 'Enter')) return false
    const field = e.currentTarget
    const atEnd = field.selectionStart === field.value.length && field.selectionEnd === field.value.length
    const action = mentionKey(e.key, { index, count: shown.length, query, atEnd })
    if (!action) return false
    e.preventDefault()
    e.stopPropagation()
    if (action.kind === 'move') setAt({ draft, index: action.index })
    else if (action.kind === 'close') setClosed(draft)
    else pick(shown[index]!)
    return true
  }

  return { shown, index, onKey }
}

/** The chips over the box: each person's face and name, each agent's. */
export function MentionChips({ botId, choices, index, peopled, dimmed, pick }: {
  botId: string
  choices: readonly MentionChoice<Bot>[]
  /** The highlighted chip; -1 for none. */
  index: number
  peopled: boolean
  dimmed: Set<string>
  pick: (choice: MentionChoice<Bot>) => void
}) {
  const store = useStore()
  const faces = useGroupFaces(store, store.bots.get(botId))
  const face = (choice: Extract<MentionChoice<Bot>, { kind: 'person' }>) => {
    const { person, name, role } = choice.person
    // Without a key only the owner can be looked up: anyone else would get the owner's face.
    const ref = person !== null || role === 'Owner' ? faces.face(botId, person) : null
    return <PersonFace seed={ref?.seed ?? name} sky={ref?.sky} name={name} src={ref ? faces.photo(botId, ref) : null} size={18} />
  }
  return (
    <div className={peopled ? 'mentions peopled' : 'mentions'}>
      {choices.map((choice, i) => {
        const unanswering = choice.kind === 'agent' && !!choice.agent.hqAgent && dimmed.has(choice.agent.hqAgent)
        return (
          <button
            key={choice.id}
            ref={i === index ? (el) => { void el?.scrollIntoView({ block: 'nearest', inline: 'nearest' }) } : undefined}
            className={`press mention ${choice.kind} ${unanswering ? 'dimmed' : ''} ${i === index ? 'highlight' : ''}`}
            // Keep the caret in the box.
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => pick(choice)}
          >
            {choice.kind === 'agent' ? <BotAvatar bot={choice.agent} size={18} animated={false} /> : face(choice)}
            {/* A plain span with people, so the stylesheet picks the face: a person's in Inter, an agent's in its own. */}
            {peopled ? <span className="mention-name">{choice.name}</span> : <Text size="subheadline" tone="text">{choice.name}</Text>}
            {unanswering ? <Text size="footnote" tone="secondary">won't answer here</Text> : null}
          </button>
        )
      })}
    </div>
  )
}
