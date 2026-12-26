import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type RefObject } from 'react'
import { isModelName, levelsFor, searchModels, byProvider, type PickModel } from '@shared/model-catalog'
import { pickModel, type ModelPick } from '@shared/model-pick'
import type { ListsSnapshot, ModelLists } from '@shared/model-lists'
import { Icon } from '../../../components/Icon'
import { EffortColumn } from './EffortColumn'
import { EngineRail } from './EngineRail'
import { ModelPane, type Row, type Section } from './ModelPane'

const PANEL = 520
const BODY = 262

/**
 * The popover above the model chip. It has every key while it is open: the window listener runs before the New chat
 * view's, so Escape clears or closes this and never the sheet.
 */
export function ModelPopover({ lists, logo, snapshot, pick, fallbackEngine, initialQuery, anchor, onPick, onClose }: {
  lists: ModelLists
  logo: (engine: string) => string
  snapshot: ListsSnapshot
  pick: ModelPick | null
  fallbackEngine: string
  initialQuery: string
  anchor: RefObject<HTMLDivElement | null>
  onPick: (pick: ModelPick | null) => void
  onClose: (focusChip: boolean) => void
}) {
  const engines = snapshot.engines ?? []
  const [chosen, setChosen] = useState<string | null>(pick?.engine ?? null)
  const shown = engines.find((e) => e.id === chosen) ?? engines.find((e) => e.id === fallbackEngine) ?? engines[0]
  const engine = shown?.id
  const [query, setQuery] = useState(initialQuery)
  const searching = query.trim() !== ''
  const [highlight, setHighlight] = useState<string | null>(null)
  const panel = useRef<HTMLDivElement>(null)
  const input = useRef<HTMLInputElement>(null)
  const [place, setPlace] = useState<CSSProperties & { narrow?: boolean; body: number }>({ visibility: 'hidden', body: BODY })

  // Upward from the chip, 8px inside the sheet; the body shrinks when there is little room and it never flips down.
  useLayoutEffect(() => {
    const measure = () => {
      // The panel's parent, not `anchor`: a child's layout effect runs before its parent's ref is set.
      const box = panel.current?.parentElement
      const chip = box?.getBoundingClientRect()
      const sheet = box?.closest('.sheet-page')?.getBoundingClientRect()
      if (!chip || !sheet) return
      const width = Math.min(PANEL, sheet.width - 16)
      const left = Math.min(Math.max(chip.left, sheet.left + 8), sheet.right - 8 - width) - chip.left
      const body = Math.max(160, Math.min(BODY, chip.top - 6 - sheet.top - 8 - 77))
      setPlace({ width, left, body, narrow: width < 480 })
    }
    measure()
    window.addEventListener('resize', measure)
    return () => window.removeEventListener('resize', measure)
  }, [])

  useEffect(() => {
    if (place.visibility !== 'hidden') input.current?.focus()
  }, [place.visibility])

  // Only the engine shown is refreshed; arrowing back to one does not load it again while this stays open.
  const refreshed = useRef(new Set<string>())
  useEffect(() => {
    if (!engine || refreshed.current.has(engine)) return
    refreshed.current.add(engine)
    void lists.load(engine)
  }, [engine, lists])
  const ids = engines.map((e) => e.id).join(' ')
  useEffect(() => {
    if (searching && ids) void lists.loadMissing(ids.split(' '))
  }, [searching, ids, lists])

  const state = engine ? lists.list(engine) : null
  const catalog = state?.catalog ?? null

  const row = (engineId: string, model: PickModel, effort?: string): Row => ({ key: `${engineId}\n${model.id}`, engine: engineId, model, effort })
  const sections: Section[] = []
  const found: string[] = []
  if (searching) {
    for (const e of engines) {
      const list = lists.list(e.id)
      const hits = list.catalog ? searchModels(list.catalog, query) : []
      if (hits.length) found.push(e.id)
      if (!hits.length && !(list.loading && !list.catalog)) continue
      sections.push({ key: e.id, engine: e, loading: !hits.length, rows: hits.map((h) => row(e.id, h.model, h.effort)) })
    }
    // Engines still starting go last, so results don't move down as they arrive.
    sections.sort((a, b) => Number(a.loading) - Number(b.loading))
  } else if (engine && catalog) {
    for (const g of byProvider(catalog.models)) {
      sections.push({ key: g.provider ?? '', provider: g.provider ?? undefined, rows: g.models.map((m) => row(engine, m)) })
    }
  }
  const rows = sections.flatMap((s) => s.rows)
  // A typed id goes to the engine picked in the rail: when nothing matches, or when that engine has no list to match.
  const typed = query.trim()
  const useTyped = shown && !state?.signedOut && searching && isModelName(typed) && (!rows.length || (!state?.loading && !catalog?.models.length))
  const typedRow: Row | null = useTyped ? { key: 'typed', engine: shown.id, typed } : null
  if (typedRow) rows.push(typedRow)

  const current = pick?.model ? `${pick.engine}\n${pick.model}` : null
  const lit = rows.find((r) => r.key === highlight) ?? rows.find((r) => r.key === current) ?? rows[0]
  const move = (by: number) => {
    if (!lit) return
    const at = Math.min(rows.length - 1, Math.max(0, rows.indexOf(lit) + by))
    setHighlight(rows[at]!.key)
  }

  useEffect(() => {
    panel.current?.querySelector('[data-lit]')?.scrollIntoView({ block: 'nearest' })
  }, [lit?.key, engine, place.visibility])

  const choose = (r: Row) => {
    const list = lists.list(r.engine)
    const model = r.model ? { id: r.model.id, name: r.model.name } : { id: r.typed! }
    const offered = list.catalog ? levelsFor(list.catalog, model.id) : []
    onPick(pickModel(pick, r.engine, model, offered, r.effort))
    setChosen(r.engine)
  }
  const chooseAndClose = (r: Row) => {
    choose(r)
    onClose(true)
  }

  // The effort column is for the picked model, or the engine's default when the pick is another engine's or none.
  const picked = pick && pick.engine === engine ? pick : null
  const offered = catalog && !searching ? levelsFor(catalog, picked?.model) : []
  const setEffort = (level: string | null) => {
    if (!engine) return
    onPick({ engine, ...(picked?.model ? { model: picked.model, ...(picked.name ? { name: picked.name } : {}) } : {}), ...(level ? { effort: level } : {}) })
    onClose(true)
  }

  const key = useRef<(e: KeyboardEvent) => void>(() => {})
  key.current = (e) => {
    // An input method's Return picks its candidate, never a model.
    if (e.isComposing || e.keyCode === 229) return
    const done = () => {
      e.preventDefault()
      e.stopPropagation()
    }
    const target = e.target as HTMLElement
    if (e.key === 'Escape') {
      done()
      if (query) setQuery('')
      else onClose(true)
      return
    }
    if (e.metaKey && /^[1-9]$/.test(e.key)) return done()
    if (e.metaKey || e.ctrlKey || e.altKey) return
    if (e.key === 'Tab') {
      done()
      const stops = [...(panel.current?.querySelectorAll<HTMLElement>('[data-stop]') ?? [])]
      const at = stops.findIndex((s) => s === target || s.contains(target))
      stops[(at + (e.shiftKey ? -1 : 1) + stops.length) % stops.length]?.focus()
      return
    }
    // The effort list and the buttons keep their own keys.
    if (target.closest('[role="radiogroup"], button[data-stop]')) return
    if (e.key === 'ArrowUp' || e.key === 'ArrowDown') move(e.key === 'ArrowUp' ? -1 : 1)
    else if (e.key === 'PageUp' || e.key === 'PageDown') move(e.key === 'PageUp' ? -8 : 8)
    else if (e.key === 'Home' || e.key === 'End') move(e.key === 'Home' ? -rows.length : rows.length)
    else if ((e.key === 'ArrowLeft' || e.key === 'ArrowRight') && !query && engine) {
      const at = engines.findIndex((x) => x.id === engine) + (e.key === 'ArrowLeft' ? -1 : 1)
      const next = engines[at]
      if (next) {
        setChosen(next.id)
        setHighlight(null)
      }
    } else if (e.key === 'Enter') {
      if (lit) chooseAndClose(lit)
    } else return
    done()
  }
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => key.current(e)
    const onPointer = (e: PointerEvent) => {
      if (!anchor.current?.contains(e.target as Node)) onClose(false)
    }
    window.addEventListener('keydown', onKey, true)
    window.addEventListener('pointerdown', onPointer, true)
    return () => {
      window.removeEventListener('keydown', onKey, true)
      window.removeEventListener('pointerdown', onPointer, true)
    }
  }, [])

  const { narrow, body, ...style } = place
  const showEffort = !searching && offered.length > 0
  return (
    <div ref={panel} className={`model-popover${narrow ? ' narrow' : ''}`} role="dialog" aria-label="Choose a model" style={style}>
      <div className="model-search">
        <Icon name="magnifyingglass" size={12} scaled={false} color="var(--tertiary)" />
        <input
          ref={input}
          data-stop
          value={query}
          placeholder="Search models"
          spellCheck={false}
          role="combobox"
          aria-label="Search models"
          aria-expanded="true"
          aria-controls="model-options"
          aria-activedescendant={lit ? `model-row-${rows.indexOf(lit)}` : undefined}
          onChange={(e) => {
            setQuery(e.target.value)
            setHighlight(null)
          }}
        />
        {query ? (
          <button type="button" className="model-clear" aria-label="Clear search" onClick={() => { setQuery(''); input.current?.focus() }}>
            <Icon name="xmark.circle.fill" size={11} scaled={false} color="var(--tertiary)" />
          </button>
        ) : null}
      </div>
      <div className="model-divider" />
      <div className="model-body" style={{ height: body }}>
        <EngineRail
          logo={logo}
          engines={engines}
          shown={found.length ? null : (engine ?? null)}
          matches={searching ? found : null}
          signedOut={(id) => lists.list(id).signedOut}
          onShow={(id) => {
            setChosen(id)
            setQuery('')
            setHighlight(null)
            input.current?.focus()
          }}
        />
        <ModelPane
          logo={logo}
          engine={shown}
          enginesError={snapshot.engines ? null : snapshot.enginesError}
          state={state}
          sections={sections}
          rows={rows}
          typedRow={typedRow}
          searching={searching}
          query={query}
          lit={lit}
          current={current}
          onHighlight={setHighlight}
          onClick={(r) => {
            if (searching) chooseAndClose(r)
            else {
              choose(r)
              input.current?.focus()
            }
          }}
          onRetry={() => {
            if (engine) void lists.load(engine)
            else void lists.loadEngines()
          }}
        />
        {showEffort ? <EffortColumn levels={offered} value={picked ? (picked.effort ?? 'default') : null} onSet={setEffort} /> : null}
      </div>
      <div className="model-divider" />
      <div className="model-foot">
        <button type="button" data-stop className="model-row" onClick={() => { onPick(null); onClose(true) }}>
          <span className="model-check">{pick ? null : <Icon name="checkmark" size={11} weight="semibold" scaled={false} />}</span>
          <span className="model-name">Default</span>
          <span className="model-description">Quick chat’s engine and model</span>
        </button>
      </div>
    </div>
  )
}
