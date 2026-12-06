import { useMemo } from 'react'
import type { ShareLevel } from '@shared/host-contract.gen'
import { addBackLabel, levelMeaning, levelName, removedLine, signedInLine } from '@shared/people-share'
import { Button, SegmentedChoice, Switch } from '../../components/Controls'
import { ModalHeader, Sheet, SheetPage } from '../../components/Overlay'
import { HStack, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import type { BotStore } from '../../store/bot-store'
import { shareDepsFor } from '../../store/people-cloud'
import { ShareModel, type ShareDeps } from '../../store/share-agents'
import { ownerAgents } from '../settings/BotGuestsView'
import './people.css'

const LEVELS: { id: ShareLevel; label: string }[] = [
  { id: 'ask', label: levelName('ask') },
  { id: 'work', label: levelName('work') },
]

/** The body of "Share with <name>": agents as tick boxes, one level line, Share. Used in the popover and under the agent's Share. */
export function SharePanel({ store, userId, name, email, preset = [], firstShare, deps, onDone }: {
  store: BotStore
  userId: string
  name: string
  /** The contact answer's `other.email`: shown only to the code's owner, and only until the first share. */
  email?: string | null
  preset?: string[]
  firstShare: boolean
  deps?: ShareDeps
  onDone: () => void
}) {
  const model = useMemo(() => new ShareModel(deps ?? shareDepsFor(store), userId, preset), [store, userId, deps]) // eslint-disable-line react-hooks/exhaustive-deps
  useModel(model)
  const agents = useMemo(() => ownerAgents(store), [store])
  const phase = model.phase
  const subline = firstShare ? signedInLine(email) : null
  const shared = phase.kind === 'shared'
  return (
    <SheetPage>
      <ModalHeader title={`Share with ${name}`} subtitle={subline ?? undefined} />
      <VStack gap={14} className="people-body">
        {agents.length === 0 ? <Text size="callout" tone="secondary">No agents on this computer yet.</Text> : (
          <VStack gap={8}>
            {agents.map((a) => (
              <Switch key={a.id} on={model.agents.includes(a.id)} label={`Share ${a.name}`} onChange={() => model.toggle(a.id)} disabled={model.busy}>{a.name}</Switch>
            ))}
          </VStack>
        )}
        <VStack gap={6} className="people-level">
          <SegmentedChoice<ShareLevel> selection={model.level} options={LEVELS} onChange={(l) => model.setLevel(l)} />
          <Text size="footnote" tone="secondary">{levelMeaning(model.level)}</Text>
        </VStack>
        {phase.kind === 'removed' ? (
          <div className="people-note" role="status">
            <span>{removedLine(name)}</span>
            {phase.canAddBack ? <Button kind="secondary" onClick={() => void model.addBack()} disabled={phase.working}>{addBackLabel(name)}</Button> : null}
          </div>
        ) : null}
        {phase.kind === 'failed' ? <Text size="footnote" tone="secondary" role="status">{phase.text}</Text> : null}
        {shared ? <Text size="footnote" tone="secondary" role="status">{phase.result.sent ? `Shared with ${name}.` : `Shared with ${name}. The card sends when the cloud is reachable.`}</Text> : null}
        <HStack gap={8}>
          <Spacer />
          <Button kind="secondary" onClick={onDone}>{shared ? 'Done' : 'Cancel'}</Button>
          <Button onClick={() => void model.share()} disabled={model.busy || model.agents.length === 0 || shared}>{model.busy ? 'Sharing…' : `Share with ${name}`}</Button>
        </HStack>
      </VStack>
    </SheetPage>
  )
}

/** "Share with <name>" as its own sheet: from a contact's row and from Add people's "Share an agent with <name>". */
export function SharePopover({ store, userId, name, email, preset, firstShare, open, onClose }: {
  store: BotStore
  userId: string
  name: string
  email?: string | null
  preset?: string[]
  firstShare: boolean
  open: boolean
  onClose: () => void
}) {
  return (
    <Sheet className="settings-sheet" open={open} onClose={onClose} width={400}>
      {open ? <SharePanel store={store} userId={userId} name={name} email={email} preset={preset} firstShare={firstShare} onDone={onClose} /> : null}
    </Sheet>
  )
}
