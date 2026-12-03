import type { Face } from '../components/Avatar'
import type { Place, Received, Block as ContractBlock, Target } from '../../shared/blocks-contract.gen.ts'

/** A block as the renderer holds it: `decodeBlock`'s answer. */
export type DecodedBlock = Received<ContractBlock>

/** One kind of block, narrowed from the union by its `type`. */
export type Of<T extends DecodedBlock['type']> = Extract<DecodedBlock, { type: T }>

/** What the host hands every block. Callbacks only: a block never calls the host itself. */
export interface BlockHost {
  place: Place
  /** The host's clock in ms; with it a choice past `until` reads "No longer needed". */
  now?: number
  /** A host file id (an image, a thumbnail) to something the page may load; nothing when the host doesn't hold it (yet). */
  resolveFile?: (id: string) => string | undefined
  /** An agent's face and colour (`kith:<palette id>`); an agent the app can't place gets a letter tile and the neutral tint. */
  resolveAgent?: (agent: string) => { face: Face; color?: string } | undefined
  /** Large text or a narrow column: trails move under the title, facts and metrics stack, a chart is a facts list. */
  large?: boolean
  onOpen?: (target: Target) => void
  onPick?: (ids: string[]) => void
  onSubmit?: (values: Record<string, string>) => void
  /** The form's "Not now". */
  onDecline?: () => void
}

export interface BlockProps extends BlockHost {
  block: DecodedBlock
}
