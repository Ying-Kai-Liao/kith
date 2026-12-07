import { Icon } from '../../components/Icon'
import { artifactLabel, type ArtifactLink } from './artifact-links'
import './artifact-card.css'

/** The flat page cards under an agent message: one per claude.ai artifact link, opened in the browser. */
export function ArtifactCards({ links }: { links: ArtifactLink[] }) {
  if (!links.length) return null
  return <div className="artifact-cards">
    {links.map((l) => <button key={l.slug} type="button" className="artifact-card" aria-label={artifactLabel(l.title)} onClick={() => window.kith.app.openExternal(l.url)}>
      <span className="artifact-card-tile" aria-hidden="true"><Icon name="doc.text" size={16} color="var(--secondary)" /></span>
      <span className="artifact-card-caption">
        <span className="artifact-card-title">{l.title}</span>
        <span className="artifact-card-kind">Claude artifact</span>
      </span>
      <Icon name="arrow.up.right" size={12} color="var(--tertiary)" />
    </button>)}
  </div>
}
