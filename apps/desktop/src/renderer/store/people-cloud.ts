import type { Contact, ContactAddVia } from '../../shared/cloud-contract.gen'
import { account } from './account'
import type { AddPeopleDeps } from './add-people'
import { cacheMyCode, cachedMyCode } from './my-code-cache'
import type { BotStore } from './bot-store'
import { call } from './cloud'
import type { GuestAccountsDeps } from './guest-accounts'
import type { GuestRoutinesDeps } from './guest-routines'
import type { ShareDeps } from './share-agents'

/** The contact and code routes of the Kith cloud, signed with this device's key, as the people screens use them. */
export const peopleCloud = {
  myCode: () => call('getMyCode', [], undefined, true),
  resetMyCode: () => call('resetMyCode', [], undefined, true),
  lookupCode: (code: string) => call('lookupCode', [code], undefined, true),
  addContact: (code: string, via: ContactAddVia) => call('addContact', [], { code, via }, true),
  async contacts(): Promise<Contact[]> {
    return (await call('listContacts', [], undefined, true)).contacts
  },
  /** Undo of an end the caller made; the epoch is the ended one the caller saw. */
  undoEnd: (contactId: string, epoch: number) => call('undoEndContact', [contactId], { epoch }, true),
}

/** The real dependencies of a share: the owner's host for the share itself, the cloud for the way back to a removed contact. */
export function shareDepsFor(store: BotStore): ShareDeps {
  return {
    shareAgent: async (params) => (await store.ready()).shareAgent(params),
    unrevokePerson: async (userId) => (await store.ready()).liftRemoval(userId),
    setGuestAccounts: async (agent, person, on) => (await store.ready()).setGuestAccounts(agent, person, on),
    ...guestRoutinesDepsFor(store),
    contacts: peopleCloud.contacts,
    undoEnd: peopleCloud.undoEnd,
  }
}

/** The real dependencies of the Add people sheet. */
export function appAddPeopleDeps(): AddPeopleDeps {
  return {
    ...peopleCloud,
    myUserId: () => account.user?.userId ?? null,
    signedIn: () => account.isSignedIn,
  }
}

/** Once the account is signed in, fetches its code into the cache so the first open of Add people has it. */
export function prefetchMyCodeOnSignIn() {
  let last: string | null = null
  const run = () => {
    const id = account.user?.userId ?? null
    if (id === last) return
    last = id
    if (!id || cachedMyCode(id)) return
    peopleCloud.myCode().then((code) => cacheMyCode(id, code), () => {})
  }
  account.subscribe(run)
  run()
}

/** The owner's switches for guests' own accounts, from this computer's host. */
export function guestAccountsDepsFor(store: BotStore): GuestAccountsDeps {
  return {
    guestAccounts: async (agent) => (await store.ready()).guestAccounts(agent),
    setGuestAccounts: async (agent, person, on) => (await store.ready()).setGuestAccounts(agent, person, on),
  }
}

/** The owner's routines switches, from this computer's host. */
export function guestRoutinesDepsFor(store: BotStore): GuestRoutinesDeps {
  return {
    guestRoutines: async (agent, person) => (await store.ready()).guestRoutines(agent, person),
    setGuestRoutines: async (agent, person, on) => (await store.ready()).setGuestRoutines(agent, person, on),
  }
}
