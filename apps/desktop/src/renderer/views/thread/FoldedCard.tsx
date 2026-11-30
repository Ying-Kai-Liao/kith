import { Icon } from '../../components/Icon'
import { foldParts, type Fold } from './fold-card'

/** An answered or finished card as one pill line: a green check (red x when denied), what happened, the time. */
export function FoldedPill({ fold, time, open, toggle }: { fold: Fold; time: string; open: boolean; toggle: () => void }) {
  const { lead, rest } = foldParts(fold.text)
  return (
    <button className={fold.muted ? 'folded-pill muted press' : 'folded-pill press'} aria-expanded={open} title={open ? 'Fold the card' : 'Show the card'} onClick={toggle}>
      <Icon name={fold.ok ? 'checkmark.circle.fill' : 'xmark.circle.fill'} size={14} color={fold.muted ? 'var(--kith-muted)' : fold.ok ? 'var(--kith-positive)' : 'var(--kith-negative)'} />
      <span className="folded-pill-text">{fold.muted ? fold.text : <><b>{lead}</b>{rest}</>}</span>
      <span className="folded-pill-time">{time}</span>
    </button>
  )
}
