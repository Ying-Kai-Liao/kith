import { useRef, useState } from 'react'
import { nameProblem, NAME_MAX } from '@shared/account-name'
import { Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { PersonFace } from '../../components/kith/PersonFace'
import { Sheet } from '../../components/Overlay'
import { seenByLine, type NamePlace } from '../../lib/name-words'
import { useAccount } from '../../store/account'
import { namePrompt } from '../../store/name-gate'
import { ProfileImagePicker } from '../settings/ProfileImagePicker'
import './name-dialog.css'

/** The dialog's body (design "Asked for a name"): the name is what the button waits for; the photo, where it works, is optional. */
export function NameForm({ place, action, onSkip }: { place: NamePlace; action: string; onSkip?: () => void }) {
  const account = useAccount()
  const [name, setName] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [picking, setPicking] = useState(false)
  // A double click or Return twice saves and joins once.
  const saving = useRef(false)
  const user = account.user
  const photo = user?.hasImage ? user.avatarURL : null

  const submit = async () => {
    if (saving.current || !name.trim()) return
    const problem = nameProblem(name)
    if (problem) return setError(problem)
    saving.current = true
    setBusy(true)
    setError(null)
    try {
      const failure = await namePrompt.save(name.trim())
      setError(failure)
      // The sentence above said "name and photo", so the chat's photo line has nothing left to tell.
      if (!failure && place.photos && user) namePrompt.tellPhoto(user.userId)
    } catch {
      setError("Couldn't save your name. Check your connection and try again.")
    } finally {
      saving.current = false
      setBusy(false)
    }
  }

  return (
    <form className="name-form" onSubmit={(e) => { e.preventDefault(); void submit() }}>
      <h2 className="name-title">What’s your name?</h2>
      <p className="name-sub">{seenByLine(place)}</p>
      {place.photos ? (
        <>
          <button type="button" className="name-photo press" aria-label={photo ? 'Change photo' : 'Add a photo'} onClick={() => setPicking(true)}>
            {photo || name.trim() ? (
              <PersonFace seed={user?.userId ?? ''} name={name.trim() || null} src={photo} size={84} />
            ) : <span className="name-empty"><Icon name="person" size={32} color="var(--secondary)" /></span>}
            <span className="name-camera"><Icon name="camera" size={13} /></span>
          </button>
          <p className="name-photo-line">{photo ? <strong>Change photo</strong> : <><strong>Add a photo</strong> (optional)</>}</p>
        </>
      ) : null}
      <input className="name-field" value={name} onChange={(e) => setName(e.target.value)} placeholder="First and last name" aria-label="First and last name" maxLength={NAME_MAX} autoComplete="name" autoFocus />
      {error ? <p className="name-error" role="alert">{error}</p> : null}
      <button type="submit" className="name-go press" disabled={busy || !name.trim()}>
        {busy ? <Spinner size={14} /> : action}
      </button>
      {onSkip ? <button type="button" className="name-skip press" onClick={onSkip}>Skip</button> : null}
      <p className="name-fine">{`${place.owner ?? 'The owner'} also sees your email. Nobody else here does.`}</p>
      {place.photos ? (
        <Sheet className="settings-sheet" open={picking} onClose={() => setPicking(false)} width={420} dismissOnDim>
          <ProfileImagePicker onClose={() => setPicking(false)} />
        </Sheet>
      ) : null}
    </form>
  )
}
