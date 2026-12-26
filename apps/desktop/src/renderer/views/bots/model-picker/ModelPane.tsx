import { matchSegments, levelLabel, type PickModel } from '@shared/model-catalog'
import type { ListState } from '@shared/model-lists'
import type { QuickEngineOption } from '@shared/quick-chat'
import { AgentIcon } from '../../../components/AgentIcon'
import { Icon } from '../../../components/Icon'

export interface Row {
  key: string
  engine: string
  model?: PickModel
  effort?: string
  /** A model id as typed, not one the engine listed. */
  typed?: string
}

export interface Section {
  key: string
  /** Search results are grouped by engine; one engine's list by provider. */
  engine?: QuickEngineOption
  provider?: string
  loading?: boolean
  rows: Row[]
}

const SKELETON = [62, 48, 70, 54, 38, 66, 45, 58]
const Skeleton = ({ width }: { width: number }) => (
  <div className="model-skeleton" aria-hidden="true">
    <i style={{ width: `${width}%` }} />
  </div>
)

/** The list in the middle: one engine's models, or a search's results from all of them. */
export function ModelPane({ logo, engine, enginesError, state, sections, rows, typedRow, searching, query, lit, current, onHighlight, onClick, onRetry }: {
  logo: (engine: string) => string
  engine: QuickEngineOption | undefined
  enginesError: string | null
  state: ListState | null
  sections: Section[]
  rows: Row[]
  typedRow: Row | null
  searching: boolean
  query: string
  lit: Row | undefined
  current: string | null
  onHighlight: (key: string) => void
  onClick: (row: Row) => void
  onRetry: () => void
}) {
  const name = engine?.label ?? ''
  const catalog = state?.catalog
  const firstLoad = !searching && (engine ? !!state?.loading && !catalog : !enginesError)
  const failed = !searching && !catalog && !state?.loading ? (state?.error ?? enginesError) : null

  const option = (row: Row) => {
    const model = row.model
    return (
      <div
        key={row.key}
        id={`model-row-${rows.indexOf(row)}`}
        role="option"
        aria-selected={row.key === current}
        data-lit={row === lit ? '' : undefined}
        className={`model-row${row === lit ? ' lit' : ''}${row.typed ? ' typed' : ''}`}
        onPointerMove={() => row !== lit && onHighlight(row.key)}
        // The search field keeps the focus, so keys go on working after a click.
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => onClick(row)}
      >
        <span className="model-check">
          {row.typed ? '↵' : row.key === current ? <Icon name="checkmark" size={11} weight="semibold" scaled={false} /> : null}
        </span>
        {model ? (
          <>
            <span className="model-name">
              {searching ? matchSegments(model.name, query).map((s, i) => (s.match ? <b key={i}>{s.text}</b> : <span key={i}>{s.text}</span>)) : model.name}
            </span>
            {searching ? (
              row.effort || model.provider ? (
                <span className="model-description">
                  {model.provider}
                  {model.provider && row.effort ? ' · ' : ''}
                  {row.effort ? <b>{levelLabel(row.effort)}</b> : null}
                </span>
              ) : null
            ) : model.description ? (
              <span className="model-description">{model.description}</span>
            ) : null}
            {model.isDefault ? <span className="model-tag">Default</span> : null}
          </>
        ) : (
          <span className="model-name">
            Use <code>{row.typed}</code> with {name}
          </span>
        )}
      </div>
    )
  }

  return (
    <div className="model-pane">
      {searching ? null : (
        <div className="model-pane-header">
          <span>{name}</span>
          <span className="model-spacer" />
          {firstLoad && engine ? (
            <span className="model-starting" role="status">
              <span className="model-spinner" />
              {`Starting ${name}…`}
            </span>
          ) : engine ? (
            <button type="button" tabIndex={-1} className={`model-refresh${state?.loading ? ' spinning' : ''}`} aria-label={`Refresh ${name}’s models`} onClick={onRetry}>
              <Icon name="arrow.clockwise" size={11} scaled={false} />
            </button>
          ) : null}
        </div>
      )}
      <div id="model-options" role="listbox" aria-label="Models" className="model-list">
        {firstLoad ? SKELETON.map((w, i) => <Skeleton key={i} width={w} />) : null}
        {failed ? (
          <div className="model-message">
            <span className="model-message-title">
              {state?.signedOut ? `Signed out of ${name}` : engine ? `Couldn’t list ${name}’s models.` : 'Couldn’t list engines.'}
            </span>
            <span className="model-message-detail" title={failed}>{failed}</span>
            <button type="button" data-stop className="model-retry" onClick={onRetry}>Retry</button>
            {engine && !state?.signedOut ? <span className="model-message-detail">Or type a model ID above.</span> : null}
          </div>
        ) : null}
        {!searching && catalog && !catalog.models.length ? (
          <div className="model-message">
            <span className="model-message-title">{`${name} doesn’t list its models.`}</span>
            <span className="model-message-detail">Type a model ID above.</span>
          </div>
        ) : null}
        {searching && !sections.length ? <div className="model-note">No model matches</div> : null}
        {sections.map((s) => (
          <div key={s.key} role="group" aria-label={s.engine?.label ?? s.provider}>
            {s.engine ? (
              <div className="model-subheader engine">
                <AgentIcon registry={logo(s.engine.id)} size={12} />
                {s.engine.label}
                {s.loading ? ` · Starting ${s.engine.label}…` : ''}
              </div>
            ) : s.provider ? (
              <div className="model-subheader">{s.provider}</div>
            ) : null}
            {s.loading ? <Skeleton width={54} /> : s.rows.map(option)}
          </div>
        ))}
        {typedRow ? option(typedRow) : null}
      </div>
    </div>
  )
}
