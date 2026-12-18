import { useEffect, useState } from 'react'
import { Dialog } from '../../components/Overlay'
import { Text } from '../../components/Text'
import { Field } from '../marketplace/pieces'

/**
 * Rename a computer on the account: a field filled with its name, Cancel and Save. Save waits for a changed, non-empty name
 * and is one call while it runs; a refusal keeps the dialog open with the reason.
 */
export function RenameComputerDialog({ open, name, onClose, onSave }: { open: boolean; name: string; onClose: () => void; onSave: (name: string) => Promise<void> }) {
  const [text, setText] = useState(name)
  // The name it was opened with: a successful save refreshes `name` before the dialog has closed.
  const [from, setFrom] = useState(name)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  // Each opening starts from the computer's current name.
  useEffect(() => {
    if (!open) return
    setText(name)
    setFrom(name)
    setSaving(false)
    setError(null)
  }, [open]) // eslint-disable-line react-hooks/exhaustive-deps
  const trimmed = text.trim()
  const unchanged = trimmed === '' || trimmed === from
  const save = async () => {
    if (saving || unchanged) return
    setSaving(true)
    setError(null)
    try {
      await onSave(trimmed)
      onClose()
    } catch (e) {
      setError(`Couldn't rename: ${e instanceof Error ? e.message : String(e)}`)
      setSaving(false)
    }
  }
  return (
    <Dialog
      open={open}
      title={`Rename ${from}`}
      actions={[{ title: 'Save', keepOpen: true, disabled: saving || unchanged, action: () => void save() }]}
      onClose={onClose}
    >
      <div className="dialog-field" onKeyDown={(e) => e.key === 'Enter' && void save()}>
        <Field value={text} onChange={setText} label="Name" />
        {error ? <Text as="div" size="caption" tone="attention">{error}</Text> : null}
      </div>
    </Dialog>
  )
}
