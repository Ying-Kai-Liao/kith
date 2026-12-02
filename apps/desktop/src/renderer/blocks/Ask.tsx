import type { CSSProperties, ReactNode } from 'react'
import { LiveBot } from '../components/Avatar'
import { NEUTRAL_PAIR, pairOf } from '../components/kith/pair.ts'
import { pairStyle } from '../components/kith/pair.ts'
import '../components/kith/kith.css'
import { BlockMark } from './BlockIcon'
import { faceOf } from './Lead'
import type { BlockHost, DecodedBlock } from './types.ts'

const time = (ms: number | null | undefined) => (ms == null ? '' : new Date(ms).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' }))

/** The one-line pill an answered or expired ask folds to. Answered carries a positive check; expired none. */
export function FoldedPill({ kind, children, at }: { kind: 'answered' | 'expired'; children: ReactNode; at?: number | null }) {
  const t = time(at)
  return (
    <div className="blk-pill" role="status">
      {kind === 'answered' ? (
        <span className="blk-pill-check">
          <BlockMark mark="check" size={12} />
        </span>
      ) : null}
      <span>
        {children}
        {t ? ` · ${t}` : ''}
      </span>
    </div>
  )
}

/**
 * The decision surface choice and form sit on: the shipped decision card's tint (`.kc-decision.asking` with the
 * author agent's pair), a header of the agent's face and the ask. The host picks the tint; the block can't.
 */
export function AskSurface({ block, host, heading, children }: { block: DecodedBlock; host: BlockHost; heading?: string | null; children: ReactNode }) {
  const placed = block.agent ? host.resolveAgent?.(block.agent) : undefined
  const pair = placed?.color ? pairOf(placed.color) : NEUTRAL_PAIR
  const face = faceOf(block.agent, host.resolveAgent)
  return (
    <section className="kc-decision asking blk-ask" style={{ ...pairStyle(pair) } as CSSProperties} aria-label={heading || undefined}>
      {heading ? (
        <div className="blk-ask-head">
          {face ? (
            <span className="blk-ask-face">
              <LiveBot face={face.face} color={face.color ?? ''} size={22} id={block.agent ?? ''} animated={false} />
            </span>
          ) : null}
          <span className="blk-ask-title">{heading}</span>
        </div>
      ) : null}
      {children}
    </section>
  )
}
