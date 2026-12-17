import { useState } from 'react'
import { keyDetail } from '@shared/kith-access'
import { serviceName } from '@shared/keys-rows'
import { isAccountName, keysByService, type KeyRow } from '@shared/secret-card'
import { Button, CardForm, CardSection, Spinner, ValueRow } from '../../../components/Controls'
import { ModalHeader, Sheet, SheetPage } from '../../../components/Overlay'
import { Text } from '../../../components/Text'
import { ErrorText, Field } from '../../marketplace/pieces'
import '../../marketplace/credentials.css'

const message = (error: unknown) => (error instanceof Error ? error.message : String(error))

/**
 * What the sheet draws, from props only (the dev gallery shoots it this way). `giveable` are the saved keys the agent
 * doesn't hold; `busy` is the profile being given, or `new`. Only names go to the key card: the secret is typed in the
 * card the host opens in the agent's chat, never here.
 */
export function GiveKeyBody({ agent, giveable, adding, busy, error, disabled, onGive, onAdd, onOpenCard, onBack }: {
  agent: string
  /** null while the key list loads. */
  giveable: KeyRow[] | null
  adding: boolean
  busy: string | null
  error: string | null
  disabled: boolean
  onGive: (key: KeyRow) => void
  onAdd: () => void
  onOpenCard: (service: string, account: string) => void
  onBack: () => void
}) {
  const [service, setService] = useState('')
  const [account, setAccount] = useState('')
  if (adding) {
    const s = service.trim().toLowerCase()
    const a = account.trim().toLowerCase()
    return (
      <SheetPage className="credentials-page">
        <ModalHeader title="Add a new key" trailing={<Button kind="secondary" onClick={onBack}>Back</Button>} />
        <CardForm>
          <CardSection footer={`A card opens in ${agent}'s chat. Paste the key there; it goes to this computer's Keychain.`}>
            <Field label="Service" placeholder="Service, like github" value={service} onChange={setService} />
            <Field label="Account" placeholder="Account, like work" value={account} onChange={setAccount} />
          </CardSection>
          {error ? <ErrorText text={`Not given: ${error}`} /> : null}
          <Button disabled={!isAccountName(s) || !isAccountName(a) || disabled || busy !== null} onClick={() => onOpenCard(s, a)}>
            {busy === 'new' ? 'Opening…' : 'Open the key card'}
          </Button>
        </CardForm>
      </SheetPage>
    )
  }
  return (
    <SheetPage className="credentials-page">
      <ModalHeader title={`Give ${agent} a key`} />
      <CardForm>
        {giveable === null ? <CardSection><Text tone="secondary"><Spinner size={12} /> Loading…</Text></CardSection> : null}
        {giveable && !giveable.length ? <CardSection><Text tone="secondary">No other saved keys</Text></CardSection> : null}
        {giveable ? keysByService(giveable).map((group) => (
          <CardSection key={group.service} title={serviceName(group.service)}>
            {group.keys.map((k) => (
              <ValueRow key={k.profile} label={k.account} detail={keyDetail(k)}>
                {busy === k.profile ? <Spinner size={12} /> : null}
                <Button kind="secondary" disabled={disabled || busy !== null} onClick={() => onGive(k)}>Give</Button>
              </ValueRow>
            ))}
          </CardSection>
        )) : null}
        {giveable ? (
          <CardSection>
            <ValueRow label="Add a new key">
              <Button kind="secondary" disabled={disabled} onClick={onAdd}>Add</Button>
            </ValueRow>
          </CardSection>
        ) : null}
        {error ? <ErrorText text={`Not given: ${error}`} /> : null}
      </CardForm>
    </SheetPage>
  )
}

/**
 * "Give it a key" from the agent's Access tab: the owner's saved keys this agent doesn't hold, each with Give (grantKey,
 * the call the iPhone makes), and Add a new key, which has the host open a Key card in the agent's chat (openKeyCard).
 * Owner only: the host refuses both calls for anyone else, and the Access tab is the owner's.
 */
export function GiveKeySheet({ agent, all, open, onClose, onGive, onOpenCard }: {
  agent: string
  /** Every saved key, with who holds it. */
  all: KeyRow[] | null
  open: boolean
  onClose: () => void
  onGive: (key: KeyRow) => Promise<void>
  onOpenCard: (service: string, account: string) => Promise<void>
}) {
  const [adding, setAdding] = useState(false)
  const [busy, setBusy] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const giveable = all ? all.filter((k) => !k.agents.includes(agent)) : null
  const close = () => { setAdding(false); setError(null); onClose() }
  const run = async (token: string, op: () => Promise<void>) => {
    if (busy) return // A double click is one grant.
    setBusy(token)
    setError(null)
    try {
      await op()
      close()
    } catch (e) {
      setError(message(e))
    }
    setBusy(null)
  }
  return (
    <Sheet open={open} onClose={close} width={460} height={520}>
      <GiveKeyBody
        agent={agent}
        giveable={giveable}
        adding={adding}
        busy={busy}
        error={error}
        disabled={false}
        onGive={(k) => void run(k.profile, () => onGive(k))}
        onAdd={() => { setError(null); setAdding(true) }}
        onOpenCard={(s, a) => void run('new', () => onOpenCard(s, a))}
        onBack={() => { setError(null); setAdding(false) }}
      />
    </Sheet>
  )
}
