import type { MaybeEntry, Received } from '@shared/host-contract.gen'
import { heldSend } from '@shared/held-send'
import { asEntry, type Entry } from '@shared/models'
import type { HostClient } from '../client/host-client'

/** The host waits up to 30 s for the old engine to be gone before it answers. */
const RETRY_TIMEOUT_MS = 45_000

/** Retry on a held message. The row stays as the host has it until the host says otherwise: nothing is removed or resent. */
export class HeldRetries {
  /** Keyed by group, so two messages that go out together are one retry. */
  private going = new Set<string>()

  constructor(
    private changed: () => void,
    private withLink: <T>(op: (c: HostClient) => Promise<T>) => Promise<T>,
    private apply: (e: Entry) => void,
    private current: (e: Entry) => Entry | undefined,
    private failed: (message: string) => void,
  ) {}

  running(entry: Entry): boolean {
    const held = heldSend(entry)
    return !!held && this.going.has(`${entry.botId}:${held.group}`)
  }

  async retry(entry: Entry) {
    // A row drawn before the answer still carries `send`; the store's row is the one that counts.
    const held = heldSend(this.current(entry) ?? entry)
    if (!held) return
    const key = `${entry.botId}:${held.group}`
    if (this.going.has(key)) return
    this.going.add(key)
    this.changed()
    try {
      // No replay: a retry is only ever the person's own tap.
      const res: Received<MaybeEntry> = await this.withLink((c) => c.callHost('retrySend', { botId: entry.botId, entryId: entry.id }, RETRY_TIMEOUT_MS))
      // `apply` drops an answer older than what the events already showed.
      if (res.entry) this.apply(asEntry(res.entry))
    } catch (error) {
      this.failed(error instanceof Error ? error.message : String(error))
    } finally {
      this.going.delete(key)
      this.changed()
    }
  }
}
