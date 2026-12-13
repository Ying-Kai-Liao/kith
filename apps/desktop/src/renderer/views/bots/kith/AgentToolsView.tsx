import { Button, IconButton, Spinner } from '../../../components/Controls'
import { connectorStatusText, removableSkill, type KithAgentSkill, type KithConnector, type KithTools } from '@shared/kith-tools'

/** A connector is one row per profile: an agent can hold the same service under two logins. */
export const connectorKey = (c: Pick<KithConnector, 'name' | 'profile'>) => `c:${c.name}:${c.profile ?? ''}`
export const skillKey = (s: Pick<KithAgentSkill, 'name'>) => `s:${s.name}`

const skillKind = (s: KithAgentSkill) => (s.kind === 'linked' ? 'From GitHub' : s.kind === 'learned' ? 'Learned' : 'Its own')

/** What the section draws; no host, no state, so every state can be drawn from plain data. */
export function AgentToolsView({ tools, error, busy, retry, removeConnector, removeSkill }: {
  tools: KithTools | null
  error: string | null
  busy: string | null
  retry: () => void
  removeConnector: (c: KithConnector) => void
  removeSkill: (s: KithAgentSkill) => void
}) {
  const failed = (what: string, why: string | null) => (why ? <p className="kith-muted kith-failed" role="alert">Couldn't read {what}: {why}</p> : null)
  const connectors = tools?.connectors.filter((c) => c.status !== 'not granted') ?? []
  const nothing = tools && !connectors.length && !tools.skills.length && !tools.connectorsError && !tools.skillsError
  return (
    <section className="details-section">
      <span className="details-section-title">Connectors and skills</span>
      <div className="outlined-card kith-card">
        {!tools && !error ? <p className="kith-muted kith-loading" role="status"><Spinner size={12} /> Reading…</p> : null}
        {error ? (
          <div className="kith-tool-error">
            <p className="kith-muted kith-failed" role="alert">{error}</p>
            {!tools ? <Button kind="secondary" onClick={retry}>Retry</Button> : null}
          </div>
        ) : null}
        {tools ? (
          <>
            {failed('connectors', tools.connectorsError)}
            {failed('skills', tools.skillsError)}
            {connectors.map((c) => {
              const key = connectorKey(c)
              const problem = c.status !== 'ok'
              return (
                <div key={key} className="kith-tool">
                  <div className="kith-tool-text">
                    <strong className="kith-ellipsis">{c.name}</strong>
                    <p className={`kith-muted kith-ellipsis${problem ? ' kith-tool-problem' : ''}`} title={c.description || undefined}>
                      {connectorStatusText(c)}{c.declared ? ' · part of its package' : ''}
                    </p>
                  </div>
                  {busy === key ? <Spinner size={12} /> : <IconButton title={`Remove ${c.name}`} icon="trash" onClick={() => removeConnector(c)} />}
                </div>
              )
            })}
            {tools.skills.map((s) => (
              <div key={skillKey(s)} className="kith-tool">
                <div className="kith-tool-text">
                  <strong className="kith-ellipsis">{s.name}</strong>
                  <p className="kith-muted kith-ellipsis" title={s.description}>{skillKind(s)}{s.description ? ` · ${s.description}` : ''}</p>
                </div>
                {!removableSkill(s) ? null : busy === skillKey(s) ? <Spinner size={12} /> : (
                  <IconButton title={`Remove ${s.name}`} icon="trash" onClick={() => removeSkill(s)} />
                )}
              </div>
            ))}
            {nothing ? <p className="kith-muted">None yet. Add some from Extensions.</p> : null}
          </>
        ) : null}
      </div>
    </section>
  )
}
