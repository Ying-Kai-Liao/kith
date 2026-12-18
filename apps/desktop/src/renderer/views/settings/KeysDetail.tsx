import { useState } from 'react'
import { ago } from '@shared/bot-guests'
import { keyList, serviceName, type ConnectorInfo } from '@shared/keys-rows'
import { keysByService, type KeyRow } from '@shared/secret-card'
import { Button, CardSection, Spinner, ValueRow } from '../../components/Controls'
import { Dialog } from '../../components/Overlay'
import { Text } from '../../components/Text'
import type { KeysStore } from '../../store/keys-store'
import { ConnectorCredentialEditor } from '../marketplace/CredentialsView'
import { FormSheet } from '../marketplace/pieces'

/** What the owner asked to remove, until they confirm. */
type Ask =
  | { kind: 'remove'; key: KeyRow; agent: string }
  | { kind: 'disconnect'; connector: ConnectorInfo; agent: string }
  | { kind: 'delete'; connector: ConnectorInfo; key: string }
  | { kind: 'removeConnector'; connector: ConnectorInfo }
  | { kind: 'signOut'; connector: ConnectorInfo }

/**
 * The right-hand pane of Keys and accounts: one service's accounts or one connector's keys, who has each (with Remove),
 * Replace the key and Delete. Values are never shown; Replace opens the same sheet the Marketplace uses.
 */
export function KeysDetail({ store, selected, display, botFor }: {
  store: KeysStore
  /** `service:<name>` or `connector:<id>`. */
  selected: string
  display: (agent: string) => string
  /** The bot id an agent is on, to take a connector off it. */
  botFor: (agent: string) => string | null
}) {
  const [ask, setAsk] = useState<Ask | null>(null)
  const [replacing, setReplacing] = useState<ConnectorInfo | null>(null)
  const [kind, id] = [selected.slice(0, selected.indexOf(':')), selected.slice(selected.indexOf(':') + 1)]

  const confirm = () => {
    const a = ask
    setAsk(null)
    if (!a) return
    if (a.kind === 'remove') void store.remove(a.agent, a.key)
    else if (a.kind === 'removeConnector') void store.removeConnector(a.connector.id)
    else if (a.kind === 'signOut') void store.signOut(a.connector.id)
    else if (a.kind === 'delete') void store.clear(a.connector.id, a.key)
    else {
      const bot = botFor(a.agent)
      if (bot) void store.disconnect(bot, a.agent, a.connector.id)
      else store.fail(`${display(a.agent)} isn't on this computer.`)
    }
  }

  const dialog = ask && {
    title: ask.kind === 'remove' ? 'Remove access?' : ask.kind === 'disconnect' ? 'Remove from agent?' : ask.kind === 'removeConnector' ? `Remove ${ask.connector.name}?` : ask.kind === 'signOut' ? `Sign out of ${ask.connector.name}?` : `Delete ${ask.key}?`,
    message: ask.kind === 'remove'
      ? `${display(ask.agent)} can no longer use the ${serviceName(ask.key.service)} key ${ask.key.account}. The key stays on this computer.`
      : ask.kind === 'disconnect'
        ? `${display(ask.agent)} stops using ${ask.connector.name}. It stays installed for your other agents.`
        : ask.kind === 'signOut'
          ? `Agents that have it can't use ${ask.connector.name} until you sign in again.`
        : ask.kind === 'removeConnector'
          ? `Agents that have it lose it. The ${keyList(ask.connector).length === 0 ? 'sign-in' : 'keys'} saved for it ${keyList(ask.connector).length === 0 ? 'is' : 'are'} deleted.`
        : `${ask.connector.name} stops working until you add the key again. The agents that hold it keep it, but it has no value.`,
    action: ask.kind === 'signOut' ? 'Sign out' : ask.kind === 'remove' ? 'Remove access' : ask.kind === 'disconnect' || ask.kind === 'removeConnector' ? 'Remove' : 'Delete',
  }

  let body: React.ReactNode
  if (kind === 'service') {
    const accounts = keysByService(store.keys).find((g) => g.service === id)?.keys ?? []
    const now = Date.now()
    body = accounts.length === 0 ? <CardSection><Text tone="secondary">This key is gone.</Text></CardSection> : (
      <>
        {accounts.map((key) => (
          <CardSection key={key.profile} title={accounts.length > 1 ? key.account : 'Who has it'} footer={key.lastUsed ? `Last used ${ago(Date.parse(key.lastUsed), now)}` : 'Never used'}>
            {key.agents.length === 0 ? <Text tone="secondary">No agent has it.</Text> : null}
            {key.agents.map((agent) => (
              <ValueRow key={agent} label={display(agent)} detail="When you allow a task">
                {store.busy.has(`${key.profile}/${agent}`) ? <Spinner size={12} /> : null}
                <Button kind="secondary" disabled={store.busy.has(`${key.profile}/${agent}`)} onClick={() => setAsk({ kind: 'remove', key, agent })}>Remove</Button>
              </ValueRow>
            ))}
          </CardSection>
        ))}
      </>
    )
  } else {
    const c = store.connectors.find((x) => x.id === id)
    if (!c) {
      body = <CardSection><Text tone="secondary">This connector is gone.</Text></CardSection>
    } else {
      const keys = keyList(c)
      const who = store.available?.find((a) => a.name === c.id)?.connected ?? null
      const keyless = keys.length === 0
      const removing = store.busy.has(`${c.id}:remove`)
      const signingOut = store.busy.has(`${c.id}:signout`)
      // An OAuth sign-in of the host; Composio apps are disconnected, not signed out.
      const canSignOut = c.auth === 'signedIn' && c.kind !== 'composio'
      const clearing = keys.some((k) => store.busy.has(`${c.id}:${k.name}`))
      body = (
        <>
          {keyless ? (
            <CardSection><ValueRow label="State">{c.auth === 'signedOut' ? 'Signed out' : 'Signed in'}</ValueRow></CardSection>
          ) : (
            <CardSection title="Accounts" footer="Values stay on this computer and are never shown.">
              {keys.map((k) => <ValueRow key={k.name} label={k.name} detail={k.op ? '1Password' : null}>{k.set ? 'Key set' : 'Not set'}</ValueRow>)}
            </CardSection>
          )}
          <CardSection title="Who has it">
            {who === null ? <Text tone="secondary">Couldn't read who has it.</Text> : null}
            {who?.length === 0 ? <Text tone="secondary">No agent has it yet.</Text> : null}
            {who?.map((agent) => (
              <ValueRow key={agent} label={display(agent)} detail="When you allow a task">
                {store.busy.has(`${c.id}/${agent}`) ? <Spinner size={12} /> : null}
                <Button kind="secondary" disabled={store.busy.has(`${c.id}/${agent}`)} onClick={() => setAsk({ kind: 'disconnect', connector: c, agent })}>Remove</Button>
              </ValueRow>
            ))}
          </CardSection>
          {keyless ? null : (
          <CardSection>
            <ValueRow label="Replace the key"><Button kind="secondary" disabled={clearing} onClick={() => setReplacing(c)}>Replace</Button></ValueRow>
            {keys.filter((k) => k.set).map((k) => (
              <ValueRow key={k.name} label={keys.length === 1 ? 'Delete the key' : `Delete ${k.name}`}>
                {store.busy.has(`${c.id}:${k.name}`) ? <Spinner size={12} /> : null}
                <Button kind="secondary" className="keys-delete" disabled={store.busy.has(`${c.id}:${k.name}`)} onClick={() => setAsk({ kind: 'delete', connector: c, key: k.name })}>Delete</Button>
              </ValueRow>
            ))}
          </CardSection>
          )}
          <CardSection>
            {signingOut ? <Spinner size={12} /> : null}
            {canSignOut ? <Button kind="secondary" disabled={signingOut || removing} onClick={() => setAsk({ kind: 'signOut', connector: c })}>Sign out</Button> : null}
            {removing ? <Spinner size={12} /> : null}
            <Button kind="secondary" className="keys-delete" disabled={removing} onClick={() => setAsk({ kind: 'removeConnector', connector: c })}>Remove {c.name}</Button>
          </CardSection>
        </>
      )
    }
  }

  return (
    <>
      {store.changeError ? <CardSection><Text tone="danger" role="alert">{store.changeError}</Text></CardSection> : null}
      {body}
      <Dialog
        open={ask !== null}
        title={dialog?.title ?? ''}
        message={dialog?.message}
        actions={[{ title: dialog?.action ?? 'OK', destructive: ask?.kind !== 'signOut', action: confirm }]}
        onClose={() => setAsk(null)}
      />
      <FormSheet open={replacing !== null} onClose={() => { setReplacing(null); void store.load() }}>
        {replacing ? <ConnectorCredentialEditor key={replacing.id} connector={{ ...replacing, description: '' }} /> : null}
      </FormSheet>
    </>
  )
}
