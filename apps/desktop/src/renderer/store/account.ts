import type { SignInProvider } from '../../shared/account-config'
import { switchOffered } from '../../shared/held-accounts'
import type { HeldAccount } from '../../shared/ipc'
import type { LinkedPhoto, ProfileImageSource } from '../../shared/profile-image'
import { Observable, useModel } from '../lib/observable'

export type { SignInProvider }

export interface AccountInfo {
  userId: string
  email: string | null
  avatarURL: string | null
  photos: LinkedPhoto[]
  name: string | null
  hasImage: boolean
}

/**
 * The Kith account (Clerk, through the main process). An account never grants access to a
 * computer by itself: each one still approves this device (spec §4.2).
 */
export class AccountSession extends Observable {
  isBusy = false
  isReady = true
  isConfigured = false
  errorMessage: string | null = null
  user: AccountInfo | null = null
  cloudURL: string | null = null
  appleSignIn = false
  accounts: HeldAccount[] = []
  multiple = false

  get isSignedIn() {
    return this.user !== null
  }

  /** The Switch account menu and card show: signed in, and the build takes more than one account or already holds several. */
  get switchOffered() {
    return switchOffered(this.isSignedIn, this.multiple, this.accounts)
  }

  async start() {
    const state = await window.kith.account.state()
    this.apply(state)
    window.kith.account.onChange((s) => this.apply(s))
  }

  private apply(s: Awaited<ReturnType<typeof window.kith.account.state>>) {
    this.isReady = s.ready
    this.isConfigured = s.configured
    this.isBusy = s.busy
    this.errorMessage = s.error
    this.user = s.user
    this.cloudURL = s.cloudURL
    this.appleSignIn = s.appleSignIn
    this.accounts = s.accounts
    this.multiple = s.multiple
    this.changed()
  }

  async signIn(provider: SignInProvider) {
    await window.kith.account.signIn(provider)
  }

  async signOut() {
    await window.kith.account.signOut()
  }

  /** Whether this computer holds the account, current or not. */
  holds(userId: string) {
    return this.user?.userId === userId || this.accounts.some((a) => a.userId === userId)
  }

  /** Drops a deleted account from this computer; another held one takes over. */
  async forget(userId: string) {
    await window.kith.account.forget(userId)
  }

  /** The window follows through the account state: its computers and people reload for the new account. */
  async switchTo(sessionId: string) {
    await window.kith.account.switchTo(sessionId)
  }

  /** Resolves to a sentence to show when the image couldn't be set, else null. Every avatar follows through the account state. */
  setProfileImage(source: ProfileImageSource) {
    return window.kith.account.setProfileImage(source)
  }

  /** Reads the account from Clerk again; null when it couldn't be read. */
  refresh() {
    return window.kith.account.refresh()
  }

  /** Resolves to a sentence to show when the name couldn't be saved, else null. */
  setName(name: string) {
    return window.kith.account.setName(name)
  }

  sessionToken() {
    return window.kith.account.token()
  }
}

export const account = new AccountSession()

export function useAccount() {
  return useModel(account)
}
