import { progressFraction, progressText } from './model.ts'
import type { Of } from './types.ts'

/** How far an outcome has got: "14 of 16 merged" read as the bar's value text. */
export function ProgressView({ block }: { block: Of<'progress'> }) {
  // A block that reached here without its numbers (a gallery's hand-written one) draws nothing rather than "undefined".
  if (typeof block.done !== 'number' || typeof block.total !== 'number') return null
  const text = progressText(block.done, block.total, block.unit)
  return (
    <div className="blk-progress">
      <div className="blk-progress-line">
        <span className="blk-progress-label">{block.label}</span>
        <span className="blk-progress-count">{text}</span>
      </div>
      <div
        className="blk-progress-track"
        role="progressbar"
        aria-label={block.label}
        aria-valuemin={0}
        aria-valuenow={block.done}
        aria-valuemax={block.total}
        aria-valuetext={text}
      >
        <div className="blk-progress-bar" style={{ width: `${progressFraction(block.done, block.total) * 100}%` }} />
      </div>
    </div>
  )
}
