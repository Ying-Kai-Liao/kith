import { useEffect, useRef, useState } from 'react'
import { NAME_MAX, NAME_SAVE_FAILED, nameProblem } from '@shared/account-name'
import { Button, CardSection, Spinner } from '../../components/Controls'
import { canSaveName, editName, fieldValue, nameFooter, type NameEdit } from '../../lib/your-name'
import { account, useAccount } from '../../store/account'
import { namePrompt } from '../../store/name-gate'
// The web app draws this card outside the Settings window, so it brings the card rules with it.
import './settings-window.css'
import './name-card.css'

/** "Your name": the signed-in person's own name, changed in the row. No card when signed out. */
export function NameCard() {
  const user = useAccount().user
  const userId = user?.userId
  // A name added on another device shows here without a restart.
  useEffect(() => {
    if (userId) void account.refresh()
  }, [userId])
  // Keyed: switching accounts drops an edit of the other one's name.
  return user ? <NameRow key={user.userId} name={user.name} /> : null
}

function NameRow({ name }: { name: string | null }) {
  const [edit, setEdit] = useState<NameEdit | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  // A double click or Return twice saves once.
  const saving = useRef(false)
  const field = useRef<HTMLInputElement>(null)

  const open = () => {
    setEdit(editName(name))
    void account.refresh()
  }
  const close = () => {
    setEdit(null)
    setError(null)
  }
  const save = async () => {
    if (saving.current || !edit || !canSaveName(edit, name)) return
    const said = fieldValue(edit, name).trim()
    const problem = nameProblem(said)
    if (problem) return setError(problem)
    saving.current = true
    setBusy(true)
    setError(null)
    try {
      const failure = await namePrompt.save(said)
      if (failure) setError(failure)
      else close()
    } catch {
      setError(NAME_SAVE_FAILED)
    } finally {
      // A click on Save took the focus and lost it when the button went off; Return and Esc are the field's.
      field.current?.focus()
      saving.current = false
      setBusy(false)
    }
  }

  return (
    <CardSection footer={nameFooter(name)}>
      {edit ? (
        <div
          className="name-card-edit"
          onKeyDown={(e) => {
            if (e.key !== 'Escape' || saving.current) return
            e.preventDefault()
            e.stopPropagation()
            close()
          }}
        >
          <label htmlFor="name-card-field">Your name</label>
          <input
            id="name-card-field"
            ref={field}
            className={`name-card-field${error ? ' bad' : ''}`}
            value={fieldValue(edit, name)}
            onChange={(e) => setEdit({ ...edit, draft: e.target.value })}
            // Return that ends an input method's composition (a Chinese name) is not Save.
            onKeyDown={(e) => e.key === 'Enter' && !e.nativeEvent.isComposing && void save()}
            readOnly={busy}
            maxLength={NAME_MAX}
            autoComplete="name"
            autoFocus
          />
          <Button kind="secondary" onClick={close} disabled={busy}>Cancel</Button>
          <Button kind="secondary" className="name-card-save" onClick={() => void save()} disabled={busy || !canSaveName(edit, name)}>
            {busy ? <Spinner size={12} /> : 'Save'}
          </Button>
          {error ? <p className="name-card-error" role="alert">{error}</p> : null}
        </div>
      ) : (
        <div className="name-card-shown">
          <span>Your name</span>
          <span className="name-card-value">{name ?? 'Not set'}</span>
          <Button kind="secondary" onClick={open}>{name ? 'Edit' : 'Add'}</Button>
        </div>
      )}
    </CardSection>
  )
}
