import { useEffect, useState } from 'react'
import { levelName, signedInLine } from '@shared/people-share'
import type { Person, Role } from '@shared/people'
import { personCapLine } from '@shared/usage-limits'
import { DropdownMenu } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { SkyPatch } from '../../components/kith/BotAvatar'
import { Dialog, ModalHeader, Sheet, SheetPage } from '../../components/Overlay'
import { HStack, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import type { BotStore } from '../../store/bot-store'
import { peopleFor } from '../../store/people-store'
import { AgentFace } from './AgentFace'
import { ChoiceSheet, type Choice } from './ChoiceSheet'
import { InkButton, TextButton } from './Ink'
import { LimitRow, PersonLimitPage } from './PersonLimitPage'
import { SharePanel } from './SharePanel'
import './people.css'

const roleLevel = (r: Role) => levelName(r === 'member' ? 'work' : 'ask')

/**
 * The person view on the Mac: who they are, what they can use at which level (a tap changes it at once), Share an agent,
 * Activity in the more menu, and Remove with Undo. It replaces the Settings People page; Pause is gone.
 */
export function PersonSheet({ store, person: opened, userId, email, open, onClose }: { store: BotStore; person: Person; userId: string | null; email?: string | null; open: boolean; onClose: () => void }) {
  return (
    <Sheet className="settings-sheet" open={open} onClose={onClose} width={420}>
      {open ? <PersonSheetBody store={store} opened={opened} userId={userId} email={email} onDone={onClose} /> : null}
    </Sheet>
  )
}

export function PersonSheetBody({ store, opened, userId, email, onDone }: { store: BotStore; opened: Person; userId: string | null; email?: string | null; onDone: () => void }) {
  const people = peopleFor(store)
  useModel(people)
  // The rows follow the refreshed list, not the person as they were when the sheet opened.
  const person = people.people.find((p) => p.personId === opened.personId) ?? opened
  const [removing, setRemoving] = useState(false)
  const [choosing, setChoosing] = useState<{ title: string; choices: Choice[] } | null>(null)
  const [view, setView] = useState<'person' | 'share' | 'activity' | 'limit'>('person')
  useEffect(() => void people.loadLimit(opened.personId), [people, opened.personId])
  const cap = people.limits[opened.personId] ?? null
  const agentName = (id: string) => store.roster.find((b) => b.hqAgent === id)?.name ?? id

  if (view === 'share' && userId) {
    return <SharePanel store={store} userId={userId} name={person.name} email={email} firstShare={Object.keys(person.agents).length === 0} onDone={() => { setView('person'); void people.load() }} />
  }
  if (view === 'limit' && cap) return <PersonLimitPage store={store} personId={person.personId} name={person.name} cap={cap} onBack={() => setView('person')} />
  if (view === 'activity') return <ActivityBody store={store} personId={person.personId} onBack={() => setView('person')} />

  const removedHere = people.removed?.personId === person.personId
  const gone = person.revoked || removedHere
  const agents = Object.entries(person.agents)
  const choicesFor = (agent: string, held: Role): Choice[] => [
    { label: levelName('ask'), selected: held !== 'member', action: () => void people.setAccess(person.personId, { ...person.agents, [agent]: 'guest' }) },
    { label: levelName('work'), selected: held === 'member', action: () => void people.setAccess(person.personId, { ...person.agents, [agent]: 'member' }) },
    { label: 'Stop sharing', destructive: true, action: () => void people.removeAgent(person, agent) },
  ]
  const added = person.createdAt ? `Added ${new Date(person.createdAt).toLocaleDateString('en-GB', { day: 'numeric', month: 'short', ...(new Date(person.createdAt).getFullYear() === new Date().getFullYear() ? {} : { year: 'numeric' as const }) })}` : null
  return (
    <SheetPage>
      <ModalHeader
        title={person.name}
        trailing={
          <DropdownMenu title="More" className="people-more" items={() => [{ title: 'Activity', icon: 'clock', action: () => { setView('activity'); void people.loadAudit(person.personId) } }]}>
            <Icon name="ellipsis" size={16} />
          </DropdownMenu>
        }
      />
      <VStack gap={14} className="people-body">
        <div className="people-head">
          <SkyPatch id={person.userId ?? person.personId} size={56} />
          <Text weight="semibold">{person.name}</Text>
          {signedInLine(email) ? <Text size="footnote" tone="secondary">{signedInLine(email)}</Text> : null}
          {added ? <Text size="footnote" tone="secondary">{added}</Text> : null}
        </div>
        {gone ? (
          <VStack gap={8}>
            <Text size="callout" tone="secondary" role="status">{`${person.name} was removed.`}</Text>
            <InkButton onClick={() => void people.restorePerson(person.personId)} disabled={people.busy}>Undo</InkButton>
          </VStack>
        ) : (
          <>
            {userId ? <InkButton onClick={() => setView('share')}>Share an agent</InkButton> : null}
            <VStack gap={2}>
              <Text size="caption" tone="secondary">Can use</Text>
              {agents.length === 0 ? <Text size="callout" tone="secondary">Chat kept, nothing shared</Text> : null}
              {agents.map(([agent, held]) => (
                <button key={agent} className="people-row" onClick={() => setChoosing({ title: agentName(agent), choices: choicesFor(agent, held) })}>
                  <AgentFace agent={agent} size={28} />
                  <span className="people-row-text"><span className="people-row-name">{agentName(agent)}</span></span>
                  <span className="people-row-level">{roleLevel(held)}</span>
                  <Icon name="chevron.right" size={12} color="var(--secondary)" />
                </button>
              ))}
            </VStack>
            {cap ? <VStack gap={2}><LimitRow value={personCapLine(cap)} onOpen={() => setView('limit')} /></VStack> : null}
          </>
        )}
        {people.error ? <Text size="footnote" tone="danger">{people.error}</Text> : null}
        <HStack>
          <Spacer />
          {gone ? <TextButton onClick={onDone}>Done</TextButton> : <TextButton destructive onClick={() => setRemoving(true)}>{`Remove ${person.name}`}</TextButton>}
          <Spacer />
        </HStack>
      </VStack>
      <ChoiceSheet open={choosing !== null} title={choosing?.title ?? ''} choices={choosing?.choices ?? []} onClose={() => setChoosing(null)} />
      <Dialog
        open={removing}
        title={`Remove ${person.name}?`}
        message={`${person.name} stops using your agents and signs out of this computer. Memory and chats stay on this Mac. You can undo this.`}
        actions={[{ title: 'Remove', destructive: true, action: () => void people.removePerson(person.personId) }]}
        onClose={() => setRemoving(false)}
      />
    </SheetPage>
  )
}

function ActivityBody({ store, personId, onBack }: { store: BotStore; personId: string; onBack: () => void }) {
  const people = peopleFor(store)
  useModel(people)
  return (
    <SheetPage>
      <ModalHeader title="Activity" subtitle="What this person did on this computer" />
      <VStack gap={2} className="settings-invite-body settings-activity">
        {people.audit.length === 0 ? <Text tone="secondary">{people.busy ? 'Loading…' : 'Nothing yet.'}</Text> : null}
        {people.audit.filter((row) => row.personId === personId).map((row) => (
          <HStack key={row.id} gap={10}>
            <Text size="caption" tone="secondary" className="settings-activity-time">{new Date(row.at).toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' })}</Text>
            <Text size="caption" truncate grow>{row.method}{row.target ? ` · ${row.target}` : ''}</Text>
            <Text size="caption" tone={row.allowed ? 'secondary' : 'danger'}>{row.allowed ? 'Allowed' : 'Denied'}</Text>
          </HStack>
        ))}
        {people.error ? <Text size="footnote" tone="danger">{people.error}</Text> : null}
        <TextButton onClick={onBack}>Back</TextButton>
      </VStack>
    </SheetPage>
  )
}
