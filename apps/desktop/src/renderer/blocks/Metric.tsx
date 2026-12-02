import { Toned } from './Rows'
import type { Of } from './types.ts'

/** An 18 high, 2 wide ink line: no axes, no dots, hidden from assistive tech (the value says it). */
function Spark({ points }: { points: number[] }) {
  const lo = Math.min(...points)
  const hi = Math.max(...points)
  const span = hi - lo || 1
  const w = 100
  const d = points.map((p, i) => `${((i / (points.length - 1)) * w).toFixed(1)},${(16 - ((p - lo) / span) * 14 + 1).toFixed(1)}`).join(' ')
  return (
    <svg className="blk-spark" aria-hidden viewBox={`0 0 ${w} 18`} preserveAspectRatio="none">
      <polyline points={d} fill="none" stroke="currentColor" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" vectorEffect="non-scaling-stroke" />
    </svg>
  )
}

/** One to three figures in equal cells; at large sizes they stack. */
export function MetricView({ block }: { block: Of<'metric'> }) {
  return (
    <div className="blk-metric">
      {block.items.map((m, i) => (
        <div key={i} className="blk-metric-cell">
          <span className="blk-metric-label">{m.label}</span>
          <span className="blk-metric-value">
            {m.value}
            {m.unit ? <span className="blk-metric-unit">{m.unit}</span> : null}
          </span>
          {m.delta ? (
            <Toned tone={m.tone} className="blk-metric-delta">
              {m.delta}
            </Toned>
          ) : null}
          {m.spark && m.spark.length >= 2 ? <Spark points={m.spark} /> : null}
        </div>
      ))}
    </div>
  )
}
