import type { InvitePreviewContent, InviteState } from './cloud-contract.gen.ts'

/** What an invite is for, shown before anyone joins. The shape is the contract's: the owner's Mac seals it, the cloud stores it, this device opens it. */
export type { InvitePreviewContent, InvitePreviewLine } from './cloud-contract.gen.ts'

export interface InvitePreviewResult {
  /** Where the invite stands. A newer cloud may answer a word this build does not know. */
  state: InviteState | 'unknown'
  /** Null for an invite made before previews, or one that does not open with this link's token. */
  preview: InvitePreviewContent | null
}
