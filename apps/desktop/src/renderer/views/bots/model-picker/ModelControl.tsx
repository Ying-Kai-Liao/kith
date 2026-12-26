import { useEffect, useRef, useState } from 'react'
import { chipAria, chipTitle, pickText, usablePick, type ModelPick } from '@shared/model-pick'
import type { ModelSource, Stored } from '@shared/model-lists'
import { AgentIcon } from '../../../components/AgentIcon'
import { Icon } from '../../../components/Icon'
import { ModelPopover } from './ModelPopover'
import { useModelLists } from './use-model-lists'
import './model-picker.css'

/**
 * New chat's model chip and its popover: engine, model and effort for one quick chat. `value` is what is remembered;
 * what shows and is sent is `onUsable`'s, which is Default when the remembered engine is gone or signed out.
 */
export function ModelControl({ computer, source, logo, fallbackEngine, value, onChange, onUsable, onOpenChange, storage, initialOpen = false, initialQuery = '' }: {
  computer: string
  source: ModelSource
  /** The logo name of an engine id, for `AgentIcon`. */
  logo: (engine: string) => string
  /** Quick chat's own engine: where the rail starts on Default. */
  fallbackEngine: string
  value: ModelPick | null
  onChange: (pick: ModelPick | null) => void
  onUsable: (pick: ModelPick | null) => void
  onOpenChange: (open: boolean) => void
  storage?: Stored
  /** For the dev gallery. */
  initialOpen?: boolean
  initialQuery?: string
}) {
  const [lists, snapshot] = useModelLists(computer, source, storage)
  const [open, setOpen] = useState<{ query: string } | null>(initialOpen ? { query: initialQuery } : null)
  const chip = useRef<HTMLButtonElement>(null)
  const anchor = useRef<HTMLDivElement>(null)

  useEffect(() => {
    void lists.loadEngines()
  }, [lists])

  const pick = usablePick(value, snapshot.engines, (e) => lists.list(e).signedOut)
  useEffect(() => onUsable(pick), [JSON.stringify(pick)])
  const isOpen = open !== null
  useEffect(() => {
    onOpenChange(isOpen)
    return () => onOpenChange(false)
  }, [isOpen])

  const engine = snapshot.engines?.find((e) => e.id === pick?.engine)
  const engineName = engine?.label ?? pick?.engine ?? ''
  const text = pickText(pick, engineName)

  const close = (focus: boolean) => {
    setOpen(null)
    if (focus) chip.current?.focus()
  }

  return (
    <div ref={anchor} className="model-anchor">
      <button
        ref={chip}
        type="button"
        className={`press model-chip${isOpen ? ' open' : ''}`}
        title={chipTitle(pick, engineName)}
        aria-label={chipAria(pick, engineName)}
        aria-haspopup="dialog"
        aria-expanded={isOpen}
        onClick={() => setOpen(isOpen ? null : { query: '' })}
        onKeyDown={(e) => {
          if (isOpen || e.nativeEvent.isComposing || e.keyCode === 229 || e.metaKey || e.ctrlKey || e.altKey) return
          if (e.key === 'ArrowUp' || e.key === 'ArrowDown') setOpen({ query: '' })
          else if (e.key === 'Delete' || e.key === 'Backspace') onChange(null)
          else if (e.key.length === 1 && e.key !== ' ') setOpen({ query: e.key })
          else return
          e.preventDefault()
        }}
      >
        {text ? (
          <>
            <AgentIcon registry={logo(pick!.engine)} size={12} color="var(--text)" />
            <span className="model-chip-engine">{text.engine}</span>
            {text.model ? <span className="model-chip-model"><span className="model-chip-dot">· </span>{text.model}</span> : null}
            {text.effort ? <span className="model-chip-effort">· {text.effort}</span> : null}
          </>
        ) : (
          <>
            <Icon name="cpu" size={11} scaled={false} color="var(--tertiary)" />
            <span className="model-chip-default">Default model</span>
          </>
        )}
        <Icon name="chevron.up.chevron.down" size={9} scaled={false} color="var(--tertiary)" className="model-chip-chevron" />
      </button>
      {open ? (
        <ModelPopover
          lists={lists}
          logo={logo}
          snapshot={snapshot}
          pick={pick}
          fallbackEngine={fallbackEngine}
          initialQuery={open.query}
          anchor={anchor}
          onPick={onChange}
          onClose={close}
        />
      ) : null}
    </div>
  )
}
