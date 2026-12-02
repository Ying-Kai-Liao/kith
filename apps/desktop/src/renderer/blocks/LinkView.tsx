import type { ReactNode } from 'react'
import type { LinkTo } from '../../shared/blocks-contract.gen.ts'
import { BlockIcon, BlockMark } from './BlockIcon'
import { domainOf, openable, safeHref } from './model.ts'
import type { BlockHost, Of } from './types.ts'

const CHIP_ICON = { topic: 'topic', project: 'flag', agent: 'person', person: 'person' } as const

/** The name inside "from Migrations run once" is the semibold part. */
function Named({ label }: { label: string }) {
  const m = /^(from |in |on )(.+)$/.exec(label)
  return m ? (
    <>
      {m[1]}
      <strong>{m[2]}</strong>
    </>
  ) : (
    <strong>{label}</strong>
  )
}

/** Somewhere else in Kith or on the web. A link, not a button; one this app can't open (an unknown target, or a url that isn't https) is its label as plain text. */
export function LinkView({ block, host }: { block: Of<'link'>; host: BlockHost }) {
  const target = { to: block.to as LinkTo, ref: block.ref, href: block.href }
  const ok = openable(target)
  const isRow = block.to === 'page' || block.to === 'file' || block.to === 'url'
  const label = block.label || (block.to === 'url' ? domainOf(block.href) : '') || block.ref || ''

  const wrap = (cls: string, inner: ReactNode) => {
    if (!ok) return <span className={`${cls} kb-link-plain`}>{inner}</span>
    if (block.to === 'url') {
      return (
        <a
          className={`${cls} kb-press`}
          href={safeHref(block.href)}
          target="_blank"
          rel="noopener noreferrer"
          onClick={(e) => {
            if (host.onOpen) {
              e.preventDefault()
              host.onOpen(target)
            }
          }}
        >
          {inner}
        </a>
      )
    }
    return (
      <button className={`${cls} kb-press`} role="link" onClick={() => host.onOpen?.(target)}>
        {inner}
      </button>
    )
  }

  if (!isRow) {
    const icon = CHIP_ICON[block.to as keyof typeof CHIP_ICON]
    return (
      <div className="kb-link-wrap">
        {wrap(
          'kb-chip',
          <>
            {icon ? <BlockIcon name={icon} size={13} /> : null}
            <span>{ok ? <Named label={label} /> : label}</span>
          </>,
        )}
      </div>
    )
  }
  const thumb = block.thumb ? host.resolveFile?.(block.thumb) : undefined
  return (
    <div className="kb-link-wrap">
      {wrap(
        'kb-link-row',
        <>
          {thumb ? <img className="kb-link-thumb" src={thumb} alt="" draggable={false} /> : <span className="kb-link-thumb kb-tile">{<BlockIcon name="doc" size={18} />}</span>}
          <span className="kb-link-text">
            <span className="kb-link-title">{label}</span>
            {block.to === 'url' && domainOf(block.href) ? <span className="kb-link-domain">{domainOf(block.href)}</span> : null}
          </span>
          {ok ? <BlockMark mark="up" size={11} /> : null}
        </>,
      )}
    </div>
  )
}
