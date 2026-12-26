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
  if (store.heldRetries.running(entry)) return <Text as="div" size="caption2" tone="tertiary" role="status">Sending…</Text>
  return (
    <Text as="div" size="caption2" weight="semibold" tone="danger" className="held-send-line">
      {mark ? <HeldMark entry={entry} /> : null}
      <span>{held.text}</span>
      {canRetryHeld(entry, store.isOwner) ? (
        <>
          <span aria-hidden="true">·</span>
          <button className="held-send-retry" onClick={() => void store.heldRetries.retry(entry)}>Retry</button>
        </>
      ) : null}
    </Text>
  )
}

/** Gone while a retry runs: the message is on its way again. */
export function HeldMark({ entry }: { entry: Entry }) {
  const store = useStore()
  if (store.heldRetries.running(entry)) return null
  return <Icon name="exclamationmark.circle.fill" size={16} color="var(--danger)" />
}
