import { Button, IconButton, Spinner } from '../../../components/Controls'
import { connectorStatusDetail, connectorStatusText, removableSkill, type KithAgentSkill, type KithConnector, type KithTools } from '@shared/kith-tools'

/** A connector is one row per profile: an agent can hold the same service under two logins. */
export const connectorKey = (c: Pick<KithConnector, 'name' | 'profile'>) => `c:${c.name}:${c.profile ?? ''}`
export const skillKey = (s: Pick<KithAgentSkill, 'name'>) => `s:${s.name}`

const skillKind = (s: KithAgentSkill) => (s.kind === 'linked' ? 'From GitHub' : s.kind === 'learned' ? 'Learned' : 'Its own')

/**
 * What the section draws; no host, no state of its own, so every state can be drawn from plain data. `error` is why the
 * whole read failed (no `tools`) or why the last Remove failed (`tools` stay); `confirming` is the row asked "Remove?".
 */
export function AgentToolsView({ tools, error, busy, confirming, retry, ask, cancel, removeConnector, removeSkill }: {
  tools: KithTools | null
  error: string | null
  busy: string | null
  confirming: string | null
  retry: () => void
  ask: (key: string) => void
  cancel: () => void
  removeConnector: (c: KithConnector) => void
  removeSkill: (s: KithAgentSkill) => void
}) {
  // A failed read says that it failed; kith's own sentence is in the tooltip and the log, not in the page.
  const failed = (what: string, why: string | null) => (why ? <p className="kith-muted kith-failed" role="alert" title={why}>Couldn't load {what}.</p> : null)
  const connectors = tools?.connectors.filter((c) => c.status !== 'not granted') ?? []
  const halfFailed = !!tools && !!(tools.connectorsError || tools.skillsError)
  const nothing = tools && !connectors.length && !tools.skills.length && !halfFailed
  const trailing = (key: string, title: string, removable: boolean, remove: () => void, what: string) => {
    if (busy === key) return <Spinner size={12} />
    if (!removable) return null
    if (confirming === key) {
      return (
        <div className="kith-tool-confirm" role="group" aria-label={`Remove ${what}?`}>
          <Button kind="secondary" onClick={cancel}>Cancel</Button>
          <Button kind="primary" onClick={remove}>Remove</Button>
        </div>
      )
    }
    return <IconButton title={title} icon="trash" onClick={() => ask(key)} />
  }
  const note = (key: string, text: string) => (confirming === key ? <p className="kith-muted">{text}</p> : null)
  return (
    <section className="details-section">
      <span className="details-section-title">Connectors and skills</span>
      <div className="outlined-card kith-card">
        {!tools && !error ? <p className="kith-muted kith-loading" role="status"><Spinner size={12} /> Reading…</p> : null}
        {!tools && error ? (
          <div className="kith-tool-error">
            <p className="kith-muted kith-failed" role="alert" title={error}>Couldn't load connectors and skills.</p>
            <Button kind="secondary" onClick={retry}>Retry</Button>
          </div>
        ) : null}
        {tools && error ? <p className="kith-muted kith-failed" role="alert">{error}</p> : null}
        {tools ? (
          <>
            {failed('connectors', tools.connectorsError)}
            {failed('skills', tools.skillsError)}
            {halfFailed ? <div><Button kind="secondary" onClick={retry}>Retry</Button></div> : null}
            {connectors.map((c) => {
              const key = connectorKey(c)
              const detail = connectorStatusDetail(c)
              return (
                <div key={key}>
                  <div className="kith-tool">
                    <div className="kith-tool-text">
                      <strong className="kith-ellipsis">{c.name}</strong>
                      <p className={`kith-muted kith-ellipsis${c.status === 'ok' ? '' : ' kith-tool-problem'}`} title={detail ?? (c.description || undefined)}>{c.status === 'ok' && c.description ? c.description : connectorStatusText(c)}</p>
                    </div>
                    {trailing(key, `Remove ${c.name}`, true, () => removeConnector(c), c.name)}
                  </div>
                  {note(key, c.declared ? `Takes ${c.name} off this agent. Its package still asks for it.` : `Takes ${c.name} off this agent.`)}
                </div>
              )
            })}
            {tools.skills.map((s) => {
              const key = skillKey(s)
              return (
                <div key={key}>
                  <div className="kith-tool">
                    <div className="kith-tool-text">
                      <strong className="kith-ellipsis">{s.name}</strong>
                      <p className="kith-muted kith-ellipsis" title={s.description}>{skillKind(s)}{s.description ? ` · ${s.description}` : ''}</p>
                    </div>
                    {trailing(key, `Remove ${s.name}`, removableSkill(s), () => removeSkill(s), s.name)}
                  </div>
                  {note(key, `Takes ${s.name} off this agent.`)}
                </div>
              )
            })}
            {nothing ? <p className="kith-muted">None yet. Add some from Extensions.</p> : null}
          </>
        ) : null}
      </div>
    </section>
  )
}
