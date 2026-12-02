import { useState } from 'react'
import { AskSurface, FoldedPill } from './Ask'
import { askState, pickedLabels } from './model.ts'
import type { BlockHost, Of } from './types.ts'

/**
 * A question only the person can answer. Every option looks the same, so an agent can't steer the answer by
 * emphasis; a picked one gets the ink border until the host folds the card.
 */
export function ChoiceView({ block, host }: { block: Of<'choice'>; host: BlockHost }) {
  const [picked, setPicked] = useState<string[]>([])
  const state = askState(block, host.now)
  if (state.state === 'answered') {
    return (
      <FoldedPill kind="answered" at={state.answer.at}>
        You picked <strong>{pickedLabels(block.options, state.answer).join(', ')}</strong>
      </FoldedPill>
    )
  }
  if (state.state === 'expired') return <FoldedPill kind="expired" at={block.until}>No longer needed</FoldedPill>

  const multi = !!block.multi
  const choose = (id: string) => {
    if (!multi) {
      setPicked([id])
      host.onPick?.([id])
      return
    }
    setPicked((p) => (p.includes(id) ? p.filter((x) => x !== id) : [...p, id]))
  }
  return (
    <AskSurface block={block} host={host} heading={block.ask}>
      <div className="blk-options" role="group" aria-label={block.ask || 'Options'}>
        {block.options.map((o) => (
          <button key={o.id} className={`blk-option${picked.includes(o.id) ? ' blk-picked' : ''}`} aria-pressed={picked.includes(o.id)} onClick={() => choose(o.id)}>
            <span className="blk-option-label">{o.label}</span>
            {o.line ? <span className="blk-option-line">{o.line}</span> : null}
          </button>
        ))}
      </div>
      {multi ? (
        <div className="blk-buttons">
          <button className="blk-submit" disabled={picked.length === 0} onClick={() => host.onPick?.(picked)}>
            Send
          </button>
        </div>
      ) : null}
    </AskSurface>
  )
}
