import { useRef, useState } from 'react'
import { accessHidden, readSite } from '@shared/kith-access'
import { Button, CardForm, CardSection } from '../../../components/Controls'
import { ModalHeader, Sheet, SheetPage } from '../../../components/Overlay'
import { ErrorText, Field } from '../../marketplace/pieces'
import '../../marketplace/credentials.css'

/**
 * "Add a website": one field for a host or a pasted link. It says itself when that is no plain address or the site is
 * already listed; everything else is the host's call. `onUnsupported` is a host that has no such call.
 */
export function AddWebsiteSheet({ open, listed, disabled, onClose, onAdd, onUnsupported }: {
  open: boolean
  listed: string[]
  disabled: boolean
  onClose: () => void
  onAdd: (host: string) => Promise<void>
  onUnsupported: () => void
}) {
  const [text, setText] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  /** Bumped on close, so a late answer doesn't write into the next opening. Also stops a second send. */
  const opening = useRef(0)
  const sending = useRef(false)
  const site = readSite(text)
  const close = () => {
    opening.current++
    sending.current = false
    setText('')
    setBusy(false)
    setError(null)
    onClose()
  }
  const add = async () => {
    const { host } = site
    if (sending.current || disabled || !text.trim()) return
    if (!host) return setError('Type a plain address, like example.org.')
    if (listed.some((l) => l.toLowerCase() === host)) return setError(`${host} is already on the list.`)
    const at = opening.current
    sending.current = true
    setBusy(true)
    setError(null)
    try {
      await onAdd(host)
      if (at === opening.current) close()
    } catch (e) {
      if (accessHidden(e)) onUnsupported()
      if (at !== opening.current) return
      if (accessHidden(e)) return close()
      setError(`Couldn't add ${host}. Try again.`)
      sending.current = false
      setBusy(false)
    }
  }
  return (
    <Sheet open={open} onClose={close} width={460} height={300}>
      <SheetPage className="credentials-page">
        <ModalHeader title="Add a website" />
        <CardForm>
          <CardSection footer="Only this exact address. www.example.org is a separate one.">
            <form onSubmit={(e) => { e.preventDefault(); void add() }}>
              <Field placeholder="example.org or a link" value={text} onChange={(v) => { setText(v); setError(null) }} />
            </form>
          </CardSection>
          {error ? <ErrorText text={error} /> : null}
          <Button disabled={!text.trim() || disabled || busy} onClick={() => void add()}>
            {site.link && site.host ? `Add ${site.host}` : 'Add'}
          </Button>
        </CardForm>
      </SheetPage>
    </Sheet>
  )
}
