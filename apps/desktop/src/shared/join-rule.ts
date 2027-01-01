import type { CloudStatus } from './models'

/**
 * Whether the app may put this computer in the signed-in account with no one pressing anything. Only with the cloud on:
 * turning it back on is never done silently. A held owner change is the user's to confirm, and a computer whose last owner
 * was another account joins this one only by a press. The host holds that last rule (`claimSign`); here it saves the tries.
 */
export function joinsByItself(status: CloudStatus | null | undefined, userId: string): boolean {
  if (!status?.enabled || status.owner || status.ownerChange) return false
  return !status.lastOwner || status.lastOwner === userId
}
