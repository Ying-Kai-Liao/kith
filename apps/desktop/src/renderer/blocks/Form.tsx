import { useId, useState } from 'react'
import type { Received, Field } from '../../shared/blocks-contract.gen.ts'
import { AskSurface, FoldedPill } from './Ask'
import { answeredValues, askState, cleanValue, initialValues, missingRequired } from './model.ts'
import type { BlockHost, Of } from './types.ts'

function Control({ field, id, value, set }: { field: Received<Field>; id: string; value: string; set: (v: string) => void }) {
  switch (field.kind) {
    case 'toggle':
      return <input id={id} type="checkbox" role="switch" className="blk-switch" checked={value === 'true'} onChange={(e) => set(e.target.checked ? 'true' : 'false')} />
    case 'pickOne':
      return (
        <select id={id} className="blk-input" value={value} onChange={(e) => set(e.target.value)}>
          {value === '' ? <option value="" /> : null}
          {(field.options ?? []).map((o) => (
            <option key={o.id} value={o.id}>
              {o.label}
            </option>
          ))}
        </select>
      )
    case 'date':
      return <input id={id} type="date" className="blk-input" value={value} onChange={(e) => set(e.target.value)} />
    case 'time':
      return <input id={id} type="time" className="blk-input" value={value} onChange={(e) => set(e.target.value)} />
    case 'number':
      // A decimal string, so not type=number (it would hand back "1e3" or drop a trailing dot).
      return <input id={id} type="text" inputMode="decimal" className="blk-input" value={value} onChange={(e) => set(e.target.value)} />
    default:
      // Never a password field: a secret goes only through the host's Key card.
      return <input id={id} type="text" autoComplete="off" className="blk-input" value={value} onChange={(e) => set(e.target.value)} />
  }
}

/** A few things at once: a white group of stock controls and two equal buttons. Values leave in the formats the Field doc names. */
export function FormView({ block, host }: { block: Of<'form'>; host: BlockHost }) {
  const uid = useId()
  const [values, setValues] = useState(() => initialValues(block.fields))
  const state = askState(block, host.now)
  if (state.state === 'answered') {
    return (
      <FoldedPill kind="answered" at={state.answer.at}>
        You sent <strong>{answeredValues(block.fields, state.answer) || block.submit}</strong>
      </FoldedPill>
    )
  }
  if (state.state === 'expired') return <FoldedPill kind="expired">No longer needed</FoldedPill>

  const send = () => {
    host.onSubmit?.(Object.fromEntries(block.fields.map((f) => [f.id, cleanValue(f, values[f.id] ?? '')])))
  }
  return (
    <AskSurface block={block} host={host} heading={block.title}>
      <form
        onSubmit={(e) => {
          e.preventDefault()
          if (!missingRequired(block.fields, values)) send()
        }}
      >
        <div className="blk-form-group">
          {block.fields.map((f) => (
            <div key={f.id} className="blk-form-row">
              <label htmlFor={`${uid}-${f.id}`}>{f.label}</label>
              <Control field={f} id={`${uid}-${f.id}`} value={values[f.id] ?? ''} set={(v) => setValues((s) => ({ ...s, [f.id]: v }))} />
            </div>
          ))}
        </div>
        <div className="blk-buttons">
          <button type="submit" className="blk-submit" disabled={missingRequired(block.fields, values)}>
            {block.submit}
          </button>
          <button type="button" className="blk-decline" onClick={() => host.onDecline?.()}>
            Not now
          </button>
        </div>
      </form>
    </AskSurface>
  )
}
