import { useState, type ReactNode } from 'react'
import type { Row, Received, Tone } from '../../shared/blocks-contract.gen.ts'
import { BlockMark } from './BlockIcon'
import { LeadView } from './Lead'
import { openable, shownRows } from './model.ts'
import type { BlockHost, Of } from './types.ts'

/** A word in its tone's colour; `waiting` is the 7 pt ink dot before it. Colour is never the only signal: the word is words or a sign. */
export function Toned({ tone, children, className }: { tone?: Tone | null; children: ReactNode; className?: string }) {
  const t = tone ?? 'neutral'
  return (
    <span className={`${className ?? ''} blk-tone-${t}`}>
      {t === 'waiting' ? <i className="blk-dot" aria-hidden /> : null}
      {children}
    </span>
  )
}

function RowBody({ row, host, timeWidth }: { row: Received<Row>; host: BlockHost; timeWidth?: number }) {
  return (
    <>
      <LeadView lead={row.lead} host={host} timeWidth={timeWidth} />
      <span className="blk-row-text">
        <span className="blk-row-title">{row.title}</span>
        {row.sub ? <span className="blk-row-sub">{row.sub}</span> : null}
      </span>
      {row.trail ? (
        <Toned tone={row.tone} className="blk-row-trail">
          {row.trail}
        </Toned>
      ) : null}
    </>
  )
}

/** A short list. A page shows the contract's `shown` rows and then a count; a row with a reachable `open` is a button. */
export function RowsView({ block, host }: { block: Of<'rows'>; host: BlockHost }) {
  const [all, setAll] = useState(false)
  const limit = shownRows(host.place)
  const items = block.items
  const visible = limit !== undefined && !all ? items.slice(0, limit) : items
  const timeWidth = Math.max(0, ...items.map((r) => (r.lead?.kind === 'time' ? Array.from(r.lead.text ?? '').length : 0)))
  return (
    <div className="blk-rows">
      <ul>
        {visible.map((row, i) => {
          const open = openable(row.open) ? row.open : undefined
          return (
          <li key={i}>
            {open ? (
              <button className="blk-row blk-press" onClick={() => host.onOpen?.(open)}>
                <RowBody row={row} host={host} timeWidth={timeWidth} />
              </button>
            ) : (
              <div className="blk-row">
                <RowBody row={row} host={host} timeWidth={timeWidth} />
              </div>
            )}
          </li>
          )
        })}
      </ul>
      {limit !== undefined && items.length > limit ? (
        <button className="blk-see-all" aria-expanded={all} onClick={() => setAll(!all)}>
          {all ? 'Show fewer' : `See all ${items.length}`}
          <BlockMark mark={all ? 'upChevron' : 'down'} size={12} />
        </button>
      ) : null}
    </div>
  )
}
