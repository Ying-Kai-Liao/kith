import { useRef, useState } from 'react'
import { levelLabel } from '@shared/model-catalog'

/** One stop in the Tab order: arrows move between levels, Return or Space sets one. */
export function EffortColumn({ levels, value, onSet }: {
  levels: string[]
  /** The checked level (`default`), or null when the pick is not this engine's. */
  value: string | null
  onSet: (level: string | null) => void
}) {
  const all = ['default', ...levels]
  const [at, setAt] = useState(() => Math.max(0, all.indexOf(value ?? 'default')))
  const rows = useRef<(HTMLButtonElement | null)[]>([])
  const focused = Math.min(at, all.length - 1)
  return (
    <div className="model-effort">
      <div className="model-pane-header">Effort</div>
      <div role="radiogroup" aria-label="Effort" className="model-radios">
        {all.map((level, i) => (
          <button
            key={level}
            ref={(el) => { rows.current[i] = el }}
            type="button"
            role="radio"
            aria-checked={value === level}
            data-stop={i === focused ? '' : undefined}
            tabIndex={i === focused ? 0 : -1}
            className="model-radio"
            onClick={() => onSet(level === 'default' ? null : level)}
            onKeyDown={(e) => {
              if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return
              e.preventDefault()
              const next = Math.min(all.length - 1, Math.max(0, i + (e.key === 'ArrowUp' ? -1 : 1)))
              setAt(next)
              rows.current[next]?.focus()
            }}
          >
            <span className="model-circle" />
            {levelLabel(level)}
          </button>
        ))}
      </div>
    </div>
  )
}
