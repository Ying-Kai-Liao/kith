import { Icon } from '../../components/Icon'
import { Sheet, SheetPage } from '../../components/Overlay'
import { Text } from '../../components/Text'
import './people.css'

export interface Choice {
  label: string
  selected?: boolean
  destructive?: boolean
  action: () => void
}

/** A small sheet of choices that apply at once (a level, Stop sharing): no Save, picking closes it. */
export function ChoiceSheet({ title, choices, open, onClose }: { title: string; choices: Choice[]; open: boolean; onClose: () => void }) {
  return (
    <Sheet className="settings-sheet" open={open} onClose={onClose} width={300} dismissOnDim>
      <SheetPage>
        <div className="people-choice-title"><Text weight="semibold">{title}</Text></div>
        <div className="people-choices">
          {choices.map((c) => (
            <button key={c.label} className={`people-choice${c.destructive ? ' destructive' : ''}`} onClick={() => { c.action(); onClose() }}>
              <span>{c.label}</span>
              {c.selected ? <Icon name="checkmark" size={14} weight="semibold" /> : null}
            </button>
          ))}
        </div>
      </SheetPage>
    </Sheet>
  )
}
