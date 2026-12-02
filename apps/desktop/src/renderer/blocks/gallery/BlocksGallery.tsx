// Dev only: every shared fixture drawn in the place it names, light or dark, normal or large text. Reached only
// through a dynamic import under import.meta.env.DEV (dev/blocks.tsx); the fixtures are generated, never edited.
import { useState } from 'react'
import { decodeBlocks, type Place } from '../../../shared/blocks-contract.gen.ts'
import { Block } from '../Block'
import { FIXTURES } from './fixtures.gen.ts'
import './gallery.css'

type Scheme = 'system' | 'light' | 'dark'

/** A flat stand-in for any host file, so image and thumbnail leads show a picture. Dev only. */
const stand = (id: string) =>
  `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 90"><rect width="160" height="90" fill="#c9b79c"/><circle cx="80" cy="45" r="22" fill="#6b4f2a"/><text x="80" y="49" font-size="9" fill="#fff" text-anchor="middle">${id.slice(0, 12)}</text></svg>`)}`

const agents: Record<string, { face: { kind: 'crew'; name: string }; color: string }> = {
  video: { face: { kind: 'crew', name: 'video' }, color: 'kith:orchid' },
  personal: { face: { kind: 'crew', name: 'personal' }, color: 'kith:sky' },
  coder: { face: { kind: 'crew', name: 'coder' }, color: 'kith:sky' },
}

function Toggle<T extends string>({ value, options, onChange }: { value: T; options: T[]; onChange: (v: T) => void }) {
  return (
    <>
      {options.map((o) => (
        <button key={o} aria-pressed={value === o} onClick={() => onChange(o)}>
          {o}
        </button>
      ))}
    </>
  )
}

export function BlocksGallery() {
  const [scheme, setScheme] = useState<Scheme>('system')
  const [large, setLarge] = useState(false)
  const [log, setLog] = useState('')
  const note = (what: string) => (v?: unknown) => setLog(`${what} ${v === undefined ? '' : JSON.stringify(v)}`)
  return (
    <div className="kbg" data-scheme={scheme}>
      <div className="kbg-bar">
        <Toggle value={scheme} options={['system', 'light', 'dark']} onChange={setScheme} />
        <button aria-pressed={large} onClick={() => setLarge(!large)}>
          large text
        </button>
        <span className="kith-text-code" style={{ color: 'var(--kith-muted)' }}>
          {log || `${FIXTURES.length} fixtures`}
        </span>
      </div>
      <div className="kbg-grid">
        {FIXTURES.map((f) => (
          <div key={f.path} className="kbg-fixture">
            <h3>
              {f.path}
              <span>{f.place ?? 'page'}</span>
            </h3>
            <div className="kbg-stack">
              {decodeBlocks(f.body).map((b, i) => (
                <Block
                  key={`${b.id}-${i}`}
                  block={b}
                  place={(f.place ?? 'page') as Place}
                  large={large}
                  now={Date.now()}
                  resolveFile={stand}
                  resolveAgent={(a) => agents[a]}
                  onOpen={note('open')}
                  onPick={note('pick')}
                  onSubmit={note('submit')}
                  onDecline={note('not now')}
                />
              ))}
            </div>
          </div>
        ))}
      </div>
    </div>
  )
}
