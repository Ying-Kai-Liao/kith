import { useState } from 'react'
import { foldText, parseMd, type Inline } from './model.ts'
import type { Of } from './types.ts'

function Spans({ inline }: { inline: Inline[] }) {
  return (
    <>
      {inline.map((s, i) =>
        s.kind === 'bold' ? <strong key={i}>{s.text}</strong> : s.kind === 'italic' ? <em key={i}>{s.text}</em> : s.kind === 'code' ? <code key={i}>{s.text}</code> : s.text,
      )}
    </>
  )
}

/** Words. Past the contract's foldAt characters it folds to its first lines and "more · N lines". */
export function TextView({ block }: { block: Of<'text'> }) {
  const [open, setOpen] = useState(false)
  const { shown, hidden } = foldText(block.md)
  const parts = parseMd(open ? block.md : shown)
  return (
    <div className={`blk-text ${block.style === 'note' ? 'blk-note' : 'blk-body'}`}>
      {parts.map((p, i) =>
        p.kind === 'p' ? (
          <p key={i}>
            <Spans inline={p.inline} />
          </p>
        ) : (
          <ul key={i}>
            {p.items.map((it, j) => (
              <li key={j}>
                <Spans inline={it} />
              </li>
            ))}
          </ul>
        ),
      )}
      {hidden > 0 ? (
        <button className="blk-more" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? 'Show less' : `more · ${hidden} ${hidden === 1 ? 'line' : 'lines'}`}
        </button>
      ) : null}
    </div>
  )
}

/** A block this app can't draw, or one that failed its checks: its fallback as body text, with no warning. */
export function FallbackView({ text }: { text: string }) {
  return text ? <p className="blk-text blk-body blk-fallback">{text}</p> : null
}
