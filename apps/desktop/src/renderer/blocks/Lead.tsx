import type { Lead, Received } from '../../shared/blocks-contract.gen.ts'
import { CREW } from '../../shared/crew.ts'
import { LiveBot, type Face } from '../components/Avatar'
import { ServiceLogo } from '../views/marketplace/pieces'
import { BlockIcon, hasIcon } from './BlockIcon'
import { letterOf } from './model.ts'
import type { BlockHost } from './types.ts'

/** The face for an agent id: the host's if it knows it, else a crew portrait of that name, else nothing (the caller draws a letter). */
export function faceOf(agent: string | null | undefined, resolveAgent: BlockHost['resolveAgent']): { face: Face; color?: string } | undefined {
  if (!agent) return undefined
  const hit = resolveAgent?.(agent)
  if (hit) return hit
  return (CREW as readonly string[]).includes(agent) ? { face: { kind: 'crew', name: agent } } : undefined
}

/** A row's lead, 28 wide, top-aligned. `kind` none, or one this app doesn't know, or an icon off the list, is no lead at all. */
export function LeadView({ lead, host, timeWidth }: { lead: Received<Lead> | null | undefined; host: Pick<BlockHost, 'resolveFile' | 'resolveAgent'>; timeWidth?: number }) {
  if (!lead) return null
  switch (lead.kind) {
    case 'icon': {
      const name = lead.icon ?? 'unknown'
      return hasIcon(name) ? (
        <span className="blk-lead blk-tile">
          <BlockIcon name={name} size={15} />
        </span>
      ) : null
    }
    case 'face': {
      const f = faceOf(lead.agent, host.resolveAgent)
      return f ? (
        <span className="blk-lead blk-face">
          <LiveBot face={f.face} color={f.color ?? ''} size={28} id={lead.agent ?? ''} animated={false} />
        </span>
      ) : (
        <span className="blk-lead blk-tile blk-letter" aria-hidden>
          {letterOf(lead.agent)}
        </span>
      )
    }
    case 'logo':
      return (
        <span className="blk-lead" aria-hidden>
          <ServiceLogo name={lead.service ?? ''} site={null} size={28} />
        </span>
      )
    case 'thumb': {
      const src = lead.file ? host.resolveFile?.(lead.file) : undefined
      return src ? <img className="blk-lead blk-thumb" src={src} alt="" draggable={false} /> : <span className="blk-lead blk-tile" aria-hidden />
    }
    case 'time':
      return (
        <span className="blk-lead blk-time" style={timeWidth ? { minWidth: `max(calc(52px * var(--scale)), ${timeWidth}ch)` } : undefined}>
          {lead.text}
        </span>
      )
    case 'letter':
      return (
        <span className="blk-lead blk-tile blk-letter" aria-hidden>
          {letterOf(lead.text)}
        </span>
      )
    default:
      return null
  }
}
