// A message the host kept after losing it (serve/host/src/agent/bot/sendrec.rs): a failed user entry with `data.send`, which
// `retrySend` queues again. The app shows the host's text and never reads `state`, so a new state needs no app change. A
// failed entry without `send` is a send that failed on this device (or an older host) and keeps Resend and Delete.
import { isOwnMessage, type UnsendFacts } from './room-unsend.ts'

export interface HeldSend {
  state: string
  /** The host's words for what happened, shown as they come. */
  text: string
  /** Messages sharing it go out again together. */
  group: string
}

type HeldFacts = { kind: string; data: { status?: string; send?: HeldSend } }

export function heldSend(e: HeldFacts): HeldSend | null {
  const send = e.data.send
  return e.kind === 'user' && e.data.status === 'failed' && !!send && typeof send.text === 'string' && typeof send.group === 'string' ? send : null
}

/** The owner may retry any held message they see; an invited person their own only (the host refuses others anyway). */
export const canRetryHeld = (e: UnsendFacts, isOwner: boolean): boolean => isOwner || isOwnMessage(e, true)
