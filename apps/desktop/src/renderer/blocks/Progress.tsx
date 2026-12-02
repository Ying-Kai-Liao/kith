import { progressFraction, progressText } from './model.ts'
import type { Of } from './types.ts'

/** How far an outcome has got: "14 of 16 merged" read as the bar's value text. */
export function ProgressView({ block }: { block: Of<'progress'> }) {
  const text = progressText(block.done, block.total, block.unit)
  return (
    <div className="kb-progress">
      <div className="kb-progress-line">
        <span className="kb-progress-label">{block.label}</span>
        <span className="kb-progress-count">{text}</span>
      </div>
      <div
        className="kb-progress-track"
        role="progressbar"
        aria-label={block.label}
        aria-valuemin={0}
        aria-valuenow={block.done}
        aria-valuemax={block.total}
        aria-valuetext={text}
      >
        <div className="kb-progress-bar" style={{ width: `${progressFraction(block.done, block.total) * 100}%` }} />
      </div>
    </div>
  )
}
