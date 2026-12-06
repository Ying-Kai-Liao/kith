import type { ReactNode } from 'react'
import { Icon } from '../../components/Icon'

/** The one full-width ink button of a sheet (the designer's board: no small accent pills). */
export function InkButton({ children, onClick, disabled }: { children: ReactNode; onClick: () => void; disabled?: boolean }) {
  return <button className="people-ink" onClick={onClick} disabled={disabled}>{children}</button>
}

/** A plain text button under the ink one: Cancel, Done. */
export function TextButton({ children, onClick, destructive, disabled }: { children: ReactNode; onClick: () => void; destructive?: boolean; disabled?: boolean }) {
  return <button className={`people-text-button${destructive ? ' destructive' : ''}`} onClick={onClick} disabled={disabled}>{children}</button>
}

/** A round tick: filled when picked. */
export function Tick({ on }: { on: boolean }) {
  return <span className={`people-tick${on ? ' on' : ''}`} aria-hidden>{on ? <Icon name="checkmark" size={12} weight="semibold" /> : null}</span>
}

/** The level line: "Can ask" with its meaning under it and a popup to change it. Disabled while a share is sending. */
export function LevelLine({ level, meaning, onChange, disabled }: { level: 'ask' | 'work'; meaning: string; onChange: (l: 'ask' | 'work') => void; disabled?: boolean }) {
  return (
    <div className="people-level-line">
      <div className="people-level-text">
        <span className="people-level-name">{level === 'work' ? 'Can work' : 'Can ask'}</span>
        <span className="people-level-meaning">{meaning}</span>
      </div>
      <select className="people-level-select" value={level} disabled={disabled} aria-label="Level" onChange={(e) => onChange(e.target.value as 'ask' | 'work')}>
        <option value="ask">Can ask</option>
        <option value="work">Can work</option>
      </select>
    </div>
  )
}
