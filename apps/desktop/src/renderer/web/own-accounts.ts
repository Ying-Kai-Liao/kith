import type { MyAccounts } from '../../shared/host-contract.gen.ts'
import { Observable } from '../lib/observable.ts'
import { accountsView, DISCONNECTED_TOAST, type AccountsView } from './shared-with-you.ts'

/** What the page asks of the host (the member methods of a guest's own accounts) and of the browser. */
export interface AccountsDeps {
  myAccounts(): Promise<MyAccounts>
  connect(connector: string): Promise<{ url: string }>
  use(agent: string, connector: string, on: boolean): Promise<unknown>
  disconnect(connector: string): Promise<unknown>
  /** Opens the Google sign-in in a new tab. False when the browser blocked it: the dialog then shows a link. */
  open(url: string): boolean
  now?: () => number
}

/** How long the page waits for Google before it says so and stops asking. */
export const WAIT_MS = 10 * 60_000

export type ConnectPhase =
  | { kind: 'idle' }
  | { kind: 'starting'; connector: string }
  | { kind: 'waiting'; connector: string; url: string; agents: string[]; since: number; blocked: boolean }
  /** The sign-in finished and Use with is set for `agents` (the ones that stayed on and are still allowed). */
  | { kind: 'done'; connector: string; agents: string[]; failedUse: boolean }
  | { kind: 'failed'; connector: string }
  /** The owner turned the switch off while the guest was signing in. */
  | { kind: 'off'; connector: string }
  /** The host's own sentence (a refusal, the limit of five an hour). */
  | { kind: 'refused'; text: string }

const messageOf = (e: unknown, otherwise: string) => {
  const m = (e as { message?: unknown } | null)?.message
  return typeof m === 'string' && m ? m : otherwise
}

/** The host's refusal for a guest who isn't (or is no longer) shared with. */
const goneText = (text: string) => /isn't available|not available/i.test(text)

/** One guest's own accounts on one computer: what the host says, the connect dialog's phase, and quick Use with toggles. */
export class OwnAccountsModel extends Observable {
  data: MyAccounts | null = null
  loaded = false
  /** The host's sentence for a failed read or change. */
  error: string | null = null
  /** The owner removed this guest while the page was open. */
  gone = false
  phase: ConnectPhase = { kind: 'idle' }
  /** A short capsule after a disconnect. */
  toast: string | null = null
  /** What each Use with switch shows while a call is out or queued (`agent/connector`). */
  private wanted = new Map<string, boolean>()
  private running = new Set<string>()

  private d: AccountsDeps

  constructor(d: AccountsDeps) {
    super()
    this.d = d
  }

  private now = () => (this.d.now ?? Date.now)()

  get view(): AccountsView {
    return accountsView(this.data)
  }

  /** Whether the dialog's page should keep asking the host. */
  get polling(): boolean {
    return this.phase.kind === 'waiting' && !this.tooLong
  }

  get tooLong(): boolean {
    return this.phase.kind === 'waiting' && this.now() - this.phase.since > WAIT_MS
  }

  /** The switch a Use with row shows: what the guest just asked for, else what the host says. */
  isOn(agent: string, connector: string): boolean {
    const asked = this.wanted.get(`${agent}/${connector}`)
    if (asked !== undefined) return asked
    return !!this.data?.accounts.find((a) => a.connector === connector)?.usedBy.includes(agent)
  }

  async refresh(): Promise<void> {
    try {
      this.data = await this.d.myAccounts()
      this.error = null
    } catch (e) {
      const text = messageOf(e, "Couldn't load your accounts. Try again.")
      if (goneText(text)) this.gone = true
      else this.error = text
    }
    this.loaded = true
    this.changed()
  }

  /** "Continue to Google": asks the host for the sign-in page, opens it in a new tab, and waits. `agents` are the Use with switches left on. */
  async beginConnect(connector: string, agents: string[]): Promise<void> {
    if (this.phase.kind === 'starting') return
    this.phase = { kind: 'starting', connector }
    this.changed()
    try {
      const { url } = await this.d.connect(connector)
      this.phase = { kind: 'waiting', connector, url, agents: [...agents], since: this.now(), blocked: !this.d.open(url) }
    } catch (e) {
      this.phase = { kind: 'refused', text: messageOf(e, "Couldn't start signing in. Try again.") }
    }
    this.changed()
  }

  /** "Open the sign-in page again", or the link when the browser blocked the tab. */
  reopen(): void {
    if (this.phase.kind !== 'waiting') return
    this.phase = { ...this.phase, blocked: !this.d.open(this.phase.url) }
    this.changed()
  }

  /** One look while the sign-in is open: finishes it when Google is done, names what went wrong when it isn't. */
  async tick(): Promise<void> {
    const phase = this.phase
    if (phase.kind !== 'waiting') return
    await this.refresh()
    if (this.phase !== phase) return
    if (this.gone) {
      this.phase = { kind: 'idle' }
      return this.changed()
    }
    const view = this.view
    if (view.allowed.length === 0) {
      this.phase = { kind: 'off', connector: phase.connector }
      return this.changed()
    }
    const account = this.data?.accounts.find((a) => a.connector === phase.connector)
    if (account?.state === 'connected') {
      // Use with is on for every agent the guest left on, among those still allowed.
      const agents = phase.agents.filter((a) => view.allowed.includes(a))
      let failedUse = false
      for (const agent of agents) {
        try {
          await this.d.use(agent, phase.connector, true)
        } catch {
          failedUse = true
        }
      }
      await this.refresh()
      this.phase = { kind: 'done', connector: phase.connector, agents, failedUse }
    } else if (!account || account.state === 'failed') {
      // The host dropped the sign-in (abandoned, or Google refused): nothing was connected.
      this.phase = { kind: 'failed', connector: phase.connector }
    }
    this.changed()
  }

  dismiss(): void {
    this.phase = { kind: 'idle' }
    this.changed()
  }

  /** A Use with switch. A quick second press is the latest word: one call at a time per row, the last wish wins. */
  async setUse(agent: string, connector: string, on: boolean): Promise<void> {
    const key = `${agent}/${connector}`
    this.wanted.set(key, on)
    this.changed()
    if (this.running.has(key)) return
    this.running.add(key)
    try {
      for (;;) {
        const want = this.wanted.get(key)!
        try {
          await this.d.use(agent, connector, want)
        } catch (e) {
          this.error = messageOf(e, "Couldn't change that. Try again.")
          this.wanted.delete(key)
          break
        }
        if (this.wanted.get(key) === want) {
          this.wanted.delete(key)
          break
        }
      }
    } finally {
      this.running.delete(key)
    }
    await this.refresh()
  }

  async disconnect(connector: string): Promise<boolean> {
    try {
      await this.d.disconnect(connector)
    } catch (e) {
      this.error = messageOf(e, "Couldn't disconnect. Try again.")
      this.changed()
      return false
    }
    this.toast = DISCONNECTED_TOAST
    await this.refresh()
    return true
  }

  clearToast(): void {
    this.toast = null
    this.changed()
  }
}
