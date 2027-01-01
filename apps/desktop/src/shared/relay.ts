// What crosses the bridge for reaching a Mac over the Kith cloud relay (main/relay/): the end-to-end encrypted
// channel itself stays in the main process, the window only sees calls, streams, a state and these shapes.

import {
  decodeAccessState,
  decodeComputerAccess,
  decodeComputerRole,
  receive,
  type AccessState,
  type ComputerAccess,
  type ComputerRole,
} from './cloud-contract.gen.ts'

export interface CloudFailure {
  status: number
  code: string
  message: string | null
  /** True when the request certainly never left this device. */
  unsent?: boolean
}

export type CloudResult<T> = { ok: true; value: T } | { ok: false; error: CloudFailure }

/** Where a relay channel to one Mac stands. */
export type RelayState =
  | { kind: 'connecting' }
  | { kind: 'ready' }
  /** The cloud says the Mac is off; the channel comes back by itself when it is on. */
  | { kind: 'hostOffline'; lastSeenAt: number | null }
  /** Access was removed (or, with `retrying`, the Mac couldn't confirm it just now). Stays until `restart`. */
  | { kind: 'unauthorized'; message: string; retrying?: boolean }
  /** `final`: stays until `restart` (the key doesn't match, the Mac needs an update); otherwise it is retrying. */
  | { kind: 'failed'; message: string; code: string; final: boolean }

/** The error a relay call or stream ends with. `status` 0 is the link, not the request: retrying can work. */
export interface RelayCallError {
  status: number
  message: string
  code: string
}

/** A Mac the account owns or is a member of (`GET /v1/computers`). */
export interface RelayComputer {
  computerId: string
  name: string
  role: ComputerRole
  platform: string
  signKey: string
  online: boolean
  /** The cloud's word (ComputerAccess in the cloud contract; one this version doesn't know reads as none); null without a device. */
  access: ComputerAccess | null
}

/** A pending request for this device to join a Mac; `code` is the six digits the owner checks on the Mac. */
export interface AccessTicket {
  requestId: string
  expiresAt: number
  code: string
  computerId: string
}

/** An access request's state (AccessState in the cloud contract), or one this version doesn't know. */
export type AccessProgress = AccessState | 'unknown'

/**
 * This account's part in a computer, from the cloud's row. Absent (a cloud from before invites) is the owner; a role this
 * version doesn't know reads as member (the contract's ComputerRole), so nothing owner-only shows for it.
 */
export function cloudRole(raw: unknown): ComputerRole {
  return raw === undefined || raw === null ? 'owner' : decodeComputerRole(raw)
}

/** The cloud's `access` word; one this version doesn't know reads as none (the contract's ComputerAccess). */
export function cloudAccess(raw: unknown): RelayComputer['access'] {
  return raw === undefined || raw === null ? null : decodeComputerAccess(raw)
}

/** One `GET /v1/computers` row, the same for the desktop main process and the web app. Null without a computer id. */
export function relayComputer(c: Record<string, unknown>): RelayComputer | null {
  if (typeof c.computerId !== 'string') return null
  return {
    computerId: c.computerId,
    name: typeof c.name === 'string' ? c.name : 'Mac',
    role: cloudRole(c.role),
    platform: typeof c.platform === 'string' ? c.platform : '',
    signKey: typeof c.signKey === 'string' ? c.signKey : '',
    online: c.online === true,
    access: cloudAccess(c.access),
  }
}

/** The rows of a `GET /v1/computers` answer. */
export function relayComputers(body: unknown): RelayComputer[] {
  const rows: unknown[] = receive('ComputerList', body).computers
  if (!Array.isArray(rows)) return []
  return rows.flatMap((r) => {
    const c = r && typeof r === 'object' ? relayComputer(r as Record<string, unknown>) : null
    return c ? [c] : []
  })
}

/** `GET /v1/access-requests/:id`'s `status`; one this version doesn't know (or none) is the explicit 'unknown'. */
export function accessProgress(raw: unknown): AccessProgress {
  return decodeAccessState(raw)
}
