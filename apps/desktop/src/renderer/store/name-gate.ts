// "What's your name?": a join waits here until the account has a name of its own, and someone who joined without one is
// offered the same dialog until they skip it. The dialog itself is views/account/NameDialogs.
import { paths } from '@shared/cloud-contract.gen'
import type { InviteLink } from '@shared/invite'
import { PHOTO_TOLD } from '../lib/photo-notice'
import { Observable } from '../lib/observable'
import { account } from './account'

const SKIPPED = 'kith.nameSkipped.'

export class NamePrompt extends Observable {
  /** The join that waits for a name, if one does. */
  join: { link: InviteLink; userId: string | undefined; done: () => void; stop: (e: Error) => void } | null = null
  private saving = false
  /** The account that was just read from Clerk and has no name: only for it is the later dialog shown. */
  nameless: string | null = null
  private skipped = new Set<string>()
  private told = new Set<string>()

  /**
   * Reads the account again before the later dialog: a name added on another device ends the question, and isn't
   * overwritten from an old state. A read that fails leaves the dialog closed this time.
   */
  async check(userId: string) {
    this.nameless = null
    this.changed()
    const fresh = await account.refresh()
    if (!fresh || fresh.name || account.user?.userId !== userId) return
    this.nameless = userId
    this.changed()
  }

  ask(link: InviteLink): Promise<void> {
    this.cancel()
    return new Promise((done, stop) => {
      this.join = { link, userId: account.user?.userId, done, stop }
      this.changed()
    })
  }

  /**
   * Saves to Clerk first; only then does a waiting join go on. Resolves to a sentence on failure. `saidPhoto`: the step
   * said "name and photo", so a save leaves the chat's photo line nothing to tell. Skip doesn't: they may not have read it.
   */
  async save(name: string, saidPhoto = false): Promise<string | null> {
    const userId = account.user?.userId
    this.saving = true
    let failure: string | null
    try {
      failure = await account.setName(name)
    } finally {
      this.saving = false
    }
    if (failure) return failure
    if (saidPhoto && userId) this.tellPhoto(userId)
    // Any signed-in call makes the cloud read a nameless account again, so others see the name sooner.
    void window.kith.cloud.request('GET', paths.me(), undefined, false).catch(() => {})
    this.answer()
    return null
  }

  /**
   * The account got a name some other way (Settings' "Your name", another window or device): a join waiting to ask it
   * goes on. Left to `save` while one is in flight here, which records what was told first.
   */
  named(userId: string) {
    if (!this.saving && this.join?.userId === userId) this.answer()
  }

  private answer() {
    const waiting = this.join
    this.join = null
    this.changed()
    waiting?.done()
  }

  cancel() {
    const waiting = this.join
    if (!waiting) return
    this.join = null
    this.changed()
    waiting.stop(new Error('Your name is needed to join.'))
  }

  /** Remembered per account on this device, across restarts. */
  skip(userId: string) {
    this.skipped.add(userId)
    try {
      localStorage.setItem(SKIPPED + userId, '1')
    } catch {}
    this.changed()
  }

  isSkipped(userId: string) {
    if (this.skipped.has(userId)) return true
    try {
      return localStorage.getItem(SKIPPED + userId) === '1'
    } catch {
      return false
    }
  }

  /** This account has been told its photo shows in groups; kept like a skip, and never said again here. */
  tellPhoto(userId: string) {
    this.told.add(userId)
    try {
      localStorage.setItem(PHOTO_TOLD + userId, '1')
    } catch {}
    this.changed()
  }

  /** Read from storage each time: another window may have told it. */
  wasToldPhoto(userId: string) {
    if (this.told.has(userId)) return true
    try {
      return localStorage.getItem(PHOTO_TOLD + userId) === '1'
    } catch {
      return false
    }
  }
}

export const namePrompt = new NamePrompt()
