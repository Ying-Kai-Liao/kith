import { Toned } from './Rows'
import type { Of } from './types.ts'

/** Label and value pairs in the Info card's group. A pair with no label spans both columns; at large sizes the label sits above the value. */
export function FactsView({ block }: { block: Of<'facts'> }) {
  return (
    <dl className="blk-facts">
      {block.items.map((f, i) => (
        <div key={i} className={`blk-fact${f.label ? '' : ' blk-fact-bare'}`}>
          {f.label ? <dt>{f.label}</dt> : null}
          <dd>
            <Toned tone={f.tone}>{f.value}</Toned>
          </dd>
        </div>
      ))}
    </dl>
  )
}
