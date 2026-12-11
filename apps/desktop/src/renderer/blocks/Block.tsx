import { useState } from 'react'
import { FallbackView, TextView } from './BlockText'
import { ChartView } from './Chart'
import { ChoiceView } from './Choice'
import { FactsView } from './Facts'
import { FormView } from './Form'
import { ImageView } from './ImageView'
import { LinkView } from './LinkView'
import { MetricView } from './Metric'
import { placeHolds } from './model.ts'
import { ProgressView } from './Progress'
import { RowsView } from './Rows'
import type { BlockProps, DecodedBlock } from './types.ts'
import './blocks.css'

function Body({ block, host }: { block: DecodedBlock; host: Omit<BlockProps, 'block'> }) {
  // A type this app doesn't know, one that failed its checks, or one the place doesn't hold: the fallback, no warning.
  if (block.type === 'unknown' || !placeHolds(host.place, block.type)) return <FallbackView text={block.fallback} />
  switch (block.type) {
    case 'text':
      return <TextView block={block} />
    case 'rows':
      return <RowsView block={block} host={host} />
    case 'facts':
      return <FactsView block={block} />
    case 'metric':
      return <MetricView block={block} />
    case 'chart':
      return <ChartView block={block} large={host.large} />
    case 'image':
      return <ImageView block={block} host={host} />
    case 'choice':
      return <ChoiceView block={block} host={host} />
    case 'form':
      return <FormView block={block} host={host} />
    case 'progress':
      return <ProgressView block={block} />
    case 'link':
      return <LinkView block={block} host={host} />
    // The Feed is an iOS surface for now: the twin says what these hold.
    case 'weather':
    case 'checklist':
    case 'message':
      return <FallbackView text={block.fallback} />
  }
}

/**
 * One block, drawn natively from its data. The place decides how much of it shows (a page's rows, a glance's
 * read-only metric, an ask's tint); a block carries no look. Resent with the same data changed, it crossfades in
 * 120 ms: opacity only, so nothing moves under Reduce Motion.
 */
export function Block({ block, ...host }: BlockProps) {
  const sig = JSON.stringify(block)
  const [seen, setSeen] = useState({ sig, gen: 0 })
  let gen = seen.gen
  if (seen.sig !== sig) {
    gen += 1
    setSeen({ sig, gen })
  }
  // Two names for the same animation, so a change restarts it without remounting (a form half filled keeps its state).
  const fade = gen === 0 ? '' : gen % 2 ? ' blk-fade-a' : ' blk-fade-b'
  return (
    <div className={`blk blk-place-${host.place}${host.large ? ' blk-large' : ''}${fade}`} data-block={block.type === 'unknown' ? 'unknown' : block.type}>
      <Body block={block} host={host} />
    </div>
  )
}

export type { BlockHost, BlockProps } from './types.ts'
