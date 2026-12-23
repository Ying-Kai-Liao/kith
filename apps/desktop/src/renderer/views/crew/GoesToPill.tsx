import { useRef, useState } from 'react'
import type { GoesTo } from '@shared/goes-to'
import { Icon } from '../../components/Icon'
import { AnchoredMenu, type MenuItem } from '../../components/Overlay'

/** Show each destination once, in recency order. A typed @name fixes the recipient. */
export function GoesToPill({ route, onPick }: { route: GoesTo; onPick: (key: string) => void }) {
  const [open, setOpen] = useState(false)
  const anchor = useRef<HTMLButtonElement>(null)
  if (!route.target) return null
  const items = (): MenuItem[] => route.all.map((a) => ({
    title: a.name, selected: a.key === route.target?.key, action: () => onPick(a.key),
  }))
  const pickable = route.how === 'auto' && route.all.length > 1
  return (
    <div className="cs-goes no-drag">
      <button ref={anchor} className="cs-goes-pill kith-glass" disabled={!pickable} aria-haspopup={pickable ? 'menu' : undefined} onClick={() => setOpen(true)}>
        Goes to: {route.target.name} · new session
        {pickable ? <Icon name="chevron.down" size={9} weight="bold" /> : null}
      </button>
      <AnchoredMenu open={open} onClose={() => setOpen(false)} anchor={anchor} items={items} />
    </div>
  )
}
