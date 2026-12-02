import { fmtY } from './model.ts'
import type { Of } from './types.ts'

type Chart = Of<'chart'>

/** The table every chart carries: `alt` is its caption. Out of sight on a wide page; at large sizes it is the facts list the chart becomes. */
function ChartTable({ block }: { block: Chart }) {
  const names = block.series.map((s, i) => s.name || `Series ${i + 1}`)
  const xs = block.series[0]?.points.map((p) => p.x) ?? []
  return (
    <table className="kb-chart-table">
      <caption>{block.alt}</caption>
      <thead>
        <tr>
          <th scope="col">{block.series.length > 1 ? 'When' : 'Name'}</th>
          {names.map((n, i) => (
            <th key={i} scope="col">
              {n}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {xs.map((x, r) => (
          <tr key={r}>
            <th scope="row">{x}</th>
            {block.series.map((s, i) => (
              <td key={i}>{s.points[r] ? fmtY(s.points[r].y, block.decimals, block.prefix, block.suffix) : ''}</td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  )
}

function Bars({ block }: { block: Chart }) {
  const points = block.series[0]?.points ?? []
  const max = Math.max(1, ...points.map((p) => p.y))
  return (
    <div className="kb-bars" aria-hidden>
      {points.map((p, i) => (
        <div key={i} className="kb-bar-row">
          <span className="kb-bar-label">{p.x}</span>
          <span className="kb-bar-track">
            <span className="kb-bar-fill" style={{ width: `${Math.max(0, p.y / max) * 100}%` }} />
          </span>
          <span className="kb-bar-value">{fmtY(p.y, block.decimals, block.prefix, block.suffix)}</span>
        </div>
      ))}
    </div>
  )
}

const W = 300
const H = 160
const PAD = 8

function Line({ block }: { block: Chart }) {
  const all = block.series.flatMap((s) => s.points.map((p) => p.y))
  const lo = Math.min(...all)
  const hi = Math.max(...all)
  const span = hi - lo || 1
  const first = block.series[0]?.points ?? []
  // About five axis labels, never one per point.
  const every = Math.max(1, Math.ceil(first.length / 5))
  return (
    <div className="kb-line" aria-hidden>
      <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" className="kb-line-plot">
        <line x1={0} x2={W} y1={H - 0.5} y2={H - 0.5} className="kb-line-base" vectorEffect="non-scaling-stroke" />
        {block.series.slice(0, 2).map((s, i) => {
          const n = s.points.length
          const pts = s.points.map((p, j) => `${((n < 2 ? 0 : j / (n - 1)) * W).toFixed(1)},${(H - PAD - ((p.y - lo) / span) * (H - 2 * PAD)).toFixed(1)}`).join(' ')
          return <polyline key={i} points={pts} fill="none" className={i === 0 ? 'kb-line-1' : 'kb-line-2'} vectorEffect="non-scaling-stroke" />
        })}
      </svg>
      <div className="kb-line-axis">
        {first.map((p, i) => (i % every === 0 || i === first.length - 1 ? <span key={i}>{p.x}</span> : null))}
      </div>
    </div>
  )
}

/** Bars or a line, ink only. A table with the `alt` as its caption is always there for assistive tech; large text shows it instead of the picture. */
export function ChartView({ block, large }: { block: Chart; large?: boolean }) {
  return (
    <figure className={`kb-chart${large ? ' kb-chart-list' : ''}`}>
      {block.kind === 'line' ? <Line block={block} /> : <Bars block={block} />}
      <ChartTable block={block} />
    </figure>
  )
}
