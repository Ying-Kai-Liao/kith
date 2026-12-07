import { useState } from 'react'
import { Button, Spinner } from '../../components/Controls'
import type { HostClient } from '../../client/host-client'
import { errorText, market, type CredentialStatus } from './market-models'
import { ErrorText, Field } from './pieces'

/** Persistent labels keep a filled credential field identifiable. */
export function CredentialField({ label, ...props }: Parameters<typeof Field>[0] & { label: string }) {
  return <label className="credential-field"><span>{label}</span><Field {...props} label={label} /></label>
}

/**
 * The 1Password service account token form, shared by Marketplace › Credentials and Settings › Keys. The token goes to
 * the host and is cleared from the field at once; it is never echoed or logged. Connect and Disconnect wait for the
 * request in flight, so a double click sends one.
 */
export function OnePasswordForm({ client, connected, onSaved }: {
  client: () => Promise<HostClient | null> | HostClient | null
  connected: boolean
  onSaved: (status: CredentialStatus) => void
}) {
  const [token, setToken] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const save = async (value: string) => {
    if (busy) return
    setBusy(true)
    setError(null)
    try {
      const c = await client()
      if (c) {
        onSaved(await market.setOnePasswordToken(c, value))
        setToken('')
      }
    } catch (e) {
      setError(errorText(e))
    }
    setBusy(false)
  }

  return (
    <div className="op-form" style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
      <CredentialField label="Service account token" value={token} onChange={setToken} placeholder="Paste your token" secret />
      <div><Button disabled={busy || !token} onClick={() => void save(token)}>Connect</Button></div>
      {connected ? <div><Button kind="secondary" disabled={busy} onClick={() => void save('')}>Disconnect</Button></div> : null}
      {busy ? <Spinner /> : null}
      {error ? <ErrorText text={error} /> : null}
    </div>
  )
}
