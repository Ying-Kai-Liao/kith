// "What's your name?": a join waits here until the account has a name of its own, and someone who joined without one is
// offered the same dialog once per session. The dialog itself is views/account/NameDialogs.
import { paths } from '@shared/cloud-contract.gen'
import type { InviteLink } from '@shared/invite'
import { Observable } from '../lib/observable'
import { account } from './account'

const SKIPPED = 'kith.nameSkipped.'

export class NamePrompt extends Observable {
  /** The join that waits for a name, if one does. */
  join: { link: InviteLink; done: () => void; stop: (e: Error) => void } | null = null
  private skipped = new Set<string>()

  ask(link: InviteLink): Promise<void> {
    this.cancel()
    return new Promise((done, stop) => {
      this.join = { link, done, stop }
      this.changed()
    })
  }

  /** Saves to Clerk first; only then does a waiting join go on. Resolves to a sentence on failure. */
  async save(name: string): Promise<string | null> {
    const failure = await account.setName(name)
    if (failure) return failure
    // Any signed-in call makes the cloud read a nameless account again, so others see the name sooner.
    void window.kith.cloud.request('GET', paths.me(), undefined, false).catch(() => {})
    const waiting = this.join
    this.join = null
    this.changed()
    waiting?.done()
    return null
  }

  cancel() {
    const waiting = this.join
    if (!waiting) return
    this.join = null
    this.changed()
    waiting.stop(new Error('Your name is needed to join.'))
  }

  /** Kept for this window's session only, so it is asked again the next time the app opens. */
  skip(userId: string) {
    this.skipped.add(userId)
    try {
      sessionStorage.setItem(SKIPPED + userId, '1')
    } catch {}
    this.changed()
  }

  isSkipped(userId: string) {
    if (this.skipped.has(userId)) return true
    try {
      return sessionStorage.getItem(SKIPPED + userId) === '1'
    } catch {
      return false
    }
  }
}

export const namePrompt = new NamePrompt()
