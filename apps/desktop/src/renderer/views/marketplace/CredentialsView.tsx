import { useEffect, useState } from 'react'
import { Button, CardForm, CardSection, IconButton, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { ModalHeader, SheetPage, useDismiss } from '../../components/Overlay'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { errorText, market, type CredentialStatus, type InstalledConnector } from './market-models'
import { ErrorText, Field, FormSheet, ScreenHeader, filled } from './pieces'
import { usePlugins } from './plugins'
import './credentials.css'

export function CredentialsView({ onBack }: { onBack: () => void }) {
  const dismiss = useDismiss()
  const store = useStore()
  const plugins = usePlugins(store)
  const [selected, setSelected] = useState<InstalledConnector | null>(null)
  const [token, setToken] = useState('')
  const [status, setStatus] = useState<CredentialStatus | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    void (async () => {
      await plugins.refresh()
      const client = store.client
      if (!client) return
      try {
        setStatus(await market.credentialStatus(client))
      } catch (e) {
        setError(errorText(e))
      }
    })()
  }, [plugins, store])

  const save = async (value: string) => {
    const client = store.client
    if (!client) return
    setBusy(true)
    setError(null)
    try {
      setStatus(await market.setOnePasswordToken(client, value))
      setToken('')
    } catch (e) {
      setError(errorText(e))
    }
    setBusy(false)
  }

  return (
    <SheetPage className="credentials-page">
      <ScreenHeader title="Credentials" onBack={onBack} trailing={<IconButton title="Close" icon="xmark" onClick={dismiss} />} />
      <CardForm>
        <CardSection title="Storage">
          <div className="credential-storage"><Icon name="lock.shield" size={20} /><div><strong>{status?.provider ?? 'System credential store'}</strong><p>Encrypted on the connected computer.</p></div></div>
        </CardSection>
        <CardSection title="Saved connections">
          {plugins.installedConnectors.filter((c) => c.keys.length > 0).map((c) => (
            <button key={c.id} className="plain-row-button" onClick={() => setSelected(c)}>
              <span className="credential-row-title">{c.name}</span>
              <Icon name="chevron.right" size={10} />
            </button>
          ))}
          {!plugins.installedConnectors.some((c) => c.keys.length > 0) ? <Text size="caption" tone="secondary">No saved connection credentials yet.</Text> : null}
          <Text size="caption" tone="secondary">Values stay hidden. Select a connection to replace its credentials.</Text>
        </CardSection>
        <CardSection title="1Password" footer="Use a service account with read access only to a dedicated shared vault. The 1Password CLI must be installed on the computer.">
          <span>{status?.onePasswordConnected ? 'Connected' : 'Connect a shared vault'}</span>
          <CredentialField label="Service account token" value={token} onChange={setToken} placeholder="Paste your token" secret />
          <div><Button disabled={busy || !token} onClick={() => void save(token)}>Connect</Button></div>
          {status?.onePasswordConnected ? <div><Button kind="secondary" disabled={busy} onClick={() => void save('')}>Disconnect</Button></div> : null}
          <Text size="footnote" tone="secondary">Use op://vault/item/field in a connector's credential field. Kith retrieves the value when the connector runs.</Text>
        </CardSection>
        {busy ? <Spinner /> : null}
        {error ? <ErrorText text={error} /> : null}
      </CardForm>
      <FormSheet open={selected !== null} onClose={() => setSelected(null)}>
        {selected ? <ConnectorCredentialEditor key={selected.id} connector={selected} /> : null}
      </FormSheet>
    </SheetPage>
  )
}

export function ConnectorCredentialEditor({ connector }: { connector: InstalledConnector }) {
  const store = useStore()
  const dismiss = useDismiss()
  const [fields, setFields] = useState<Record<string, string>>({})
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const save = async () => {
    const client = store.client
    if (!client) return
    setSaving(true)
    setError(null)
    try {
      await market.updateConnectorCredentials(client, connector.id, filled(fields))
      setFields({})
      dismiss()
    } catch (e) {
      setError(errorText(e))
    }
    setSaving(false)
  }

  return (
    <SheetPage>
      <ModalHeader
        title={connector.name}
        trailing={saving ? <Spinner /> : <IconButton title="Save credentials" icon="checkmark" disabled={Object.values(fields).every((v) => !v)} onClick={() => void save()} />}
      />
      <CardForm>
        <CardSection footer="Enter only the values you want to replace. You can use an op:// reference.">
          {connector.keys.map((key) => (
            <Field key={key} label={key} value={fields[key] ?? ''} placeholder={key} secret onChange={(v) => setFields((old) => ({ ...old, [key]: v }))} />
          ))}
        </CardSection>
        {error ? <ErrorText text={error} /> : null}
      </CardForm>
    </SheetPage>
  )
}

/** Persistent labels keep a filled credential field identifiable. */
function CredentialField({ label, ...props }: Parameters<typeof Field>[0] & { label: string }) {
  return <label className="credential-field"><span>{label}</span><Field {...props} label={label} /></label>
}
