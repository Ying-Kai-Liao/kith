import { Button, IconButton, Spinner } from '../../../components/Controls'
import type { InstalledConnector } from '../../marketplace/market-models'
import { AppLogo, ServiceLogo, TileIcon } from '../../marketplace/pieces'
import {
  connectionAction, connectionLine, connectionState, connectorStatusDetail, problemsFirst, removableSkill,
  type KithAgentSkill, type KithConnector, type KithTools,
} from '@shared/kith-tools'

/** A connector is one row per profile: an agent can hold the same service under two logins. */
export const connectorKey = (c: Pick<KithConnector, 'name' | 'profile'>) => `c:${c.name}:${c.profile ?? ''}`
export const skillKey = (s: Pick<KithAgentSkill, 'name'>) => `s:${s.name}`

const skillKind = (s: KithAgentSkill) => (s.kind === 'linked' ? 'From GitHub' : s.kind === 'learned' ? 'Learned' : 'Its own')

/** Rows shown before See all. */
const FIRST = 6

export type Section = 'connections' | 'skills'

/**
 * What the Connections and Skills sections draw; no host, no state of its own, so every state can be drawn from
 * plain data. `error` is why the whole read failed (no `tools`) or why the last Remove failed (`tools` stay);
 * `confirming` is the row asked "Remove?"; `connecting` is the row waiting for a sign-in and `failedConnect` the
 * row whose last Connect failed. `installed` is what this Mac has installed, by connector id: its title and logo, and
 * whether Add key has a form to open (only where a registry name exists).
 */
export function AgentToolsView({ agentName, tools, error, busy, confirming, connecting, failedConnect, expanded, installed, retry, ask, cancel, removeConnector, removeSkill, connect, cancelConnect, addKey, addConnection, expand }: {
  agentName: string
  tools: KithTools | null
  error: string | null
  busy: string | null
  confirming: string | null
  connecting: string | null
  failedConnect: string | null
  expanded: ReadonlySet<Section>
  installed: ReadonlyMap<string, InstalledConnector>
  retry: () => void
  ask: (key: string) => void
  cancel: () => void
  removeConnector: (c: KithConnector) => void
  removeSkill: (s: KithAgentSkill) => void
  connect: (c: KithConnector) => void
  cancelConnect: () => void
  addKey: (c: KithConnector) => void
  addConnection: () => void
  expand: (s: Section) => void
}) {
  // A failed read says that it failed; kith's own sentence is in the tooltip and the log, not in the page.
  const failed = (what: string, why: string | null) => (why ? <p className="kith-muted kith-failed" role="alert" title={why}>Couldn't load {what}.</p> : null)
  const connections = tools ? problemsFirst(tools.connectors) : []
  const note = (key: string, text: string) => (confirming === key ? <p className="kith-muted">{text}</p> : null)
  const remover = (key: string, title: string, remove: () => void, what: string) => {
    if (busy === key) return <Spinner size={12} />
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
  const more = (section: Section, total: number) => (total > FIRST && !expanded.has(section)
    ? <button className="plain-link small kith-see-all" onClick={() => expand(section)}>See all {total}</button>
    : null)

  const connectionRow = (c: KithConnector) => {
    const key = connectorKey(c)
    const here = installed.get(c.name)
    const title = here?.name || c.name
    const state = connectionState(c)
    const waiting = connecting === key
    const didNotWork = failedConnect === key && !waiting
    const action = connectionAction(c)
    // An unconnected row has nothing to take off: Connect is its only control.
    const removable = state !== 'notConnected'
    const pill = didNotWork ? 'Try again' : action === 'Add key' && !here?.registryName ? null : action
    const line = waiting ? 'Finish signing in in the browser.' : didNotWork ? `Couldn't connect ${title}. Nothing changed.` : connectionLine(c, agentName)
    const problem = waiting || didNotWork || (state !== 'connected' && state !== 'notConnected')
    return (
      <div key={key}>
        <div className="kith-tool">
          {here?.logo ? <AppLogo url={here.logo} name={title} size={28} /> : <ServiceLogo name={title} registryName={here?.registryName} size={28} />}
          <div className="kith-tool-text">
            <strong className="kith-ellipsis">{title}</strong>
            <p className={`kith-muted kith-ellipsis${problem ? ' kith-tool-problem' : ''}`} title={waiting ? undefined : (connectorStatusDetail(c) ?? (c.description || undefined))} role={didNotWork ? 'alert' : undefined}>{line}</p>
          </div>
          {waiting ? (
            <>
              <button className="plain-link small" onClick={cancelConnect}>Cancel</button>
              <Spinner size={12} />
            </>
          ) : busy === key ? <Spinner size={12} /> : (
            <>
              {pill ? <Button kind="secondary" title={pill === 'Add key' ? connectorStatusDetail(c) ?? undefined : undefined} onClick={() => (action === 'Add key' && !didNotWork ? addKey(c) : connect(c))}>{pill}</Button> : null}
              {removable ? remover(key, `Remove ${title}`, () => removeConnector(c), title) : null}
            </>
          )}
        </div>
        {note(key, c.declared ? `Takes ${title} off ${agentName}. Its package still asks for it.` : `Takes ${title} off ${agentName}.`)}
      </div>
    )
  }

  const skillRow = (s: KithAgentSkill) => {
    const key = skillKey(s)
    return (
      <div key={key}>
        <div className="kith-tool">
          <div className="kith-tool-text">
            <strong className="kith-ellipsis">{s.name}</strong>
            <p className="kith-muted kith-ellipsis" title={s.description}>{skillKind(s)}{s.description ? ` · ${s.description}` : ''}</p>
          </div>
          {removableSkill(s) ? remover(key, `Remove ${s.name}`, () => removeSkill(s), s.name) : null}
        </div>
        {note(key, `Takes ${s.name} off ${agentName}.`)}
      </div>
    )
  }

  const shown = <T,>(rows: T[], section: Section) => (expanded.has(section) ? rows : rows.slice(0, FIRST))
  return (
    <>
      <section className="details-section">
        <span className="details-section-title">Connections</span>
        <div className="outlined-card kith-card">
          {!tools && !error ? <p className="kith-muted kith-loading" role="status"><Spinner size={12} /> Reading…</p> : null}
          {!tools && error ? (
            <div className="kith-tool-error">
              <p className="kith-muted kith-failed" role="alert" title={error}>Couldn't load connections.</p>
              <Button kind="secondary" onClick={retry}>Retry</Button>
            </div>
          ) : null}
          {tools && error ? <p className="kith-muted kith-failed" role="alert">{error}</p> : null}
          {tools ? (
            <>
              {tools.connectorsError ? (
                <div className="kith-tool-error">
                  {failed('connections', tools.connectorsError)}
                  <Button kind="secondary" onClick={retry}>Retry</Button>
                </div>
              ) : null}
              {!connections.length && !tools.connectorsError ? <p className="kith-muted">No connections yet.</p> : null}
              {shown(connections, 'connections').map(connectionRow)}
              {more('connections', connections.length)}
              <button className="kith-tool kith-tool-add" onClick={addConnection}>
                <span className="kith-tool-tile"><TileIcon name="plus" /></span>
                <div className="kith-tool-text">
                  <strong className="kith-ellipsis">Add a connection</strong>
                  <p className="kith-muted kith-ellipsis">From the ones installed</p>
                </div>
              </button>
            </>
          ) : null}
        </div>
      </section>
      <section className="details-section">
        <span className="details-section-title">Skills</span>
        <div className="outlined-card kith-card">
          {!tools && error ? <p className="kith-muted kith-failed" role="alert">Couldn't load skills.</p> : null}
          {!tools && !error ? <p className="kith-muted kith-loading" role="status"><Spinner size={12} /> Reading…</p> : null}
          {tools ? (
            <>
              {failed('skills', tools.skillsError)}
              {!tools.skills.length && !tools.skillsError ? <p className="kith-muted">No skills yet.</p> : null}
              {shown(tools.skills, 'skills').map(skillRow)}
              {more('skills', tools.skills.length)}
            </>
          ) : null}
        </div>
      </section>
    </>
  )
}
