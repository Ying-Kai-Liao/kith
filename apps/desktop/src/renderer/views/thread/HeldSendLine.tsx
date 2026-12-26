import type { Entry } from '@shared/models'
import { canRetryHeld, heldSend } from '@shared/held-send'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'

/** Under a held message: the host's words and, for who may, one tap to send it again. `mark`: draw the mark here, for a row with no bubble of your own to put it beside. */
export function HeldSendLine({ entry, mark = false }: { entry: Entry; mark?: boolean }) {
  const store = useStore()
  const held = heldSend(entry)
  if (!held) return null
  return (
    <Text as="div" size="caption2" weight="semibold" tone="danger" className="held-send-line">
      {mark ? <HeldMark /> : null}
      <span>{held.text}</span>
      {canRetryHeld(entry, store.isOwner) ? (
        <>
          <span aria-hidden="true">·</span>
          {store.heldRetries.running(entry) ? (
            <span role="status">Sending…</span>
          ) : (
            <button className="held-send-retry" onClick={() => void store.heldRetries.retry(entry)}>Retry</button>
          )}
        </>
      ) : null}
    </Text>
  )
}

export function HeldMark() {
  return <Icon name="exclamationmark.circle.fill" size={16} color="var(--danger)" />
}
