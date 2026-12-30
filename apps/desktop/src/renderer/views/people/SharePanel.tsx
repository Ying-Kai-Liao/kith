import { useMemo } from 'react'
import type { ShareLevel } from '@shared/host-contract.gen'
import { addBackLabel, levelMeaning, removedLine, signedInLine } from '@shared/people-share'
import { calledName } from '@shared/person-name'
import { ModalHeader, Sheet, SheetPage } from '../../components/Overlay'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import type { BotStore } from '../../store/bot-store'
import { shareDepsFor } from '../../store/people-cloud'
import { ShareModel, type ShareDeps } from '../../store/share-agents'
import { sharedSwitchNote } from '../../store/guest-routines'
import { AgentFace } from './AgentFace'
import { InkButton, LevelLine, Tick } from './Ink'
import './people.css'

/** What sits under the level line: the removal note, the plain failure or the result. Never a red error for a removal. */
export function ShareNote({ share, name }: { share: ShareModel; name: string }) {
  const phase = share.phase
  if (phase.kind === 'removed') return <Text size="footnote" tone="secondary" role="status">{removedLine(name)}</Text>
  if (phase.kind === 'failed') return <Text size="footnote" tone="secondary" role="status">{phase.text}</Text>
  if (phase.kind === 'shared') {
    const line = phase.result.sent ? `Shared with ${name}.` : `Shared with ${name}. The card sends when the cloud is reachable.`
    const missed = sharedSwitchNote(name, !!phase.routinesFailed, !!phase.accountsFailed)
    return <Text size="footnote" tone="secondary" role="status">{missed ? `${line} ${missed}` : line}</Text>
  }
  return null
}

/**
 * The one ink button at the foot of a share. While the host's refusal shows, "Add <name> back" takes its place, so Share
 * is never enabled beside it; after a share it reads Done.
 */
export function ShareFoot({ share, name, label, onDone }: { share: ShareModel; name: string; label: string; onDone?: () => void }) {
  const phase = share.phase
  if (phase.kind === 'removed') {
    return phase.canAddBack ? <InkButton onClick={() => void share.addBack()} disabled={phase.working}>{addBackLabel(name)}</InkButton> : null
  }
  if (phase.kind === 'shared' && onDone) return <InkButton onClick={onDone}>Done</InkButton>
  return <InkButton onClick={() => void share.share()} disabled={share.busy || share.agents.length === 0 || phase.kind === 'shared'}>{share.busy ? 'Sharing…' : label}</InkButton>
}

/** The body of "Share with <name>": agents as rows with round ticks, one level line, one ink Share at the foot. */
export function SharePanel({ store, userId, name, email, preset = [], firstShare, deps, onDone, model: given }: {
  store: BotStore
  userId: string
  name: string
  /** The contact answer's `other.email`: shown only to the code's owner, and only until the first share. */
  email?: string | null
  preset?: string[]
  firstShare: boolean
  deps?: ShareDeps
  onDone: () => void
  /** A model already driven (the dev gallery). */
  model?: ShareModel
}) {
  const model = useMemo(() => given ?? new ShareModel(deps ?? shareDepsFor(store), userId, preset), [store, userId, deps, given]) // eslint-disable-line react-hooks/exhaustive-deps
  useModel(model)
  const called = calledName(name)
  const agents = useMemo(() => {
    const seen = new Map<string, { id: string; name: string; line: string }>()
    for (const bot of store.roster) if (bot.hqAgent && !seen.has(bot.hqAgent)) seen.set(bot.hqAgent, { id: bot.hqAgent, name: bot.name, line: bot.description })
    return [...seen.values()]
  }, [store])
  const picked = agents.filter((a) => model.agents.includes(a.id))
  const label = picked.length === 1 ? `Share ${picked[0]!.name}` : picked.length > 1 ? `Share ${picked.length} agents` : 'Share'
  return (
    <SheetPage>
      <ModalHeader title={`Share with ${called}`} subtitle={(firstShare ? signedInLine(email) : null) ?? undefined} />
      <VStack gap={12} className="people-body">
        {agents.length === 0 ? <Text size="callout" tone="secondary">No agents on this computer yet.</Text> : (
          <VStack gap={2}>
            {agents.map((a) => (
              <button key={a.id} className="people-row" role="checkbox" aria-checked={model.agents.includes(a.id)} disabled={model.busy} onClick={() => model.toggle(a.id)}>
                <AgentFace agent={a.id} size={28} />
                <span className="people-row-text">
                  <span className="people-row-name">{a.name}</span>
                  {a.line ? <span className="people-row-sub">{a.line}</span> : null}
                </span>
                <Tick on={model.agents.includes(a.id)} />
              </button>
            ))}
          </VStack>
        )}
        <LevelLine level={model.level} meaning={levelMeaning(model.level, called)} onChange={(l: ShareLevel) => model.setLevel(l)} disabled={model.busy} />
        <ShareNote share={model} name={called} />
        <div className="people-foot">
          <ShareFoot share={model} name={called} label={label} onDone={onDone} />
        </div>
      </VStack>
    </SheetPage>
  )
}

/** "Share with <name>" as its own sheet: from a contact's row and from Add people's "Share an agent with <name>". X or Esc closes it. */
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
