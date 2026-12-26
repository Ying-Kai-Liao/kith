import { useEffect, useRef } from 'react'
import type { QuickEngineOption } from '@shared/quick-chat'
import { AgentIcon } from '../../../components/AgentIcon'

/** One tile per engine. While searching (`matches` set) none is picked, and engines without a match fade. */
export function EngineRail({ engines, logo, shown, matches, signedOut, onShow }: {
  engines: QuickEngineOption[]
  logo: (engine: string) => string
  shown: string | null
  matches: string[] | null
  signedOut: (engine: string) => boolean
  onShow: (engine: string) => void
}) {
  const rail = useRef<HTMLDivElement>(null)
  useEffect(() => {
    rail.current?.querySelector('[aria-pressed="true"]')?.scrollIntoView({ block: 'nearest' })
  }, [shown])
  return (
    <div ref={rail} className="model-rail">
      {engines.map((e) => {
        const out = signedOut(e.id)
        const match = matches ? (matches.includes(e.id) ? ' hit' : ' dim') : ''
        return (
          <button
            key={e.id}
            type="button"
            tabIndex={-1}
            className={`model-tile${shown === e.id ? ' selected' : ''}${out ? ' off' : ''}${match}`}
            title={out ? `Signed out of ${e.label}` : e.label}
            aria-label={out ? `${e.label}, signed out` : e.label}
            aria-pressed={shown === e.id}
            onClick={() => onShow(e.id)}
          >
            <AgentIcon registry={logo(e.id)} size={18} />
          </button>
        )
      })}
    </div>
  )
}
