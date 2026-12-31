import { useEffect, useState } from 'react'
import { PersonFace } from '../../components/kith/PersonFace'
import { NAME_MAX } from '@shared/account-name'
import type { Contact } from '@shared/cloud-contract.gen'
import { calledName, listedPersonName, sentenceName, UNNAMED_PERSON } from '@shared/person-name'
import { agentRowLine, levelName, signedInLine } from '@shared/people-share'
import { groupProjectRows, type Person, type Role } from '@shared/people'
import { personCapLine } from '@shared/usage-limits'
import { DropdownMenu } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Dialog, ModalHeader, Sheet, SheetPage } from '../../components/Overlay'
import { HStack, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import type { BotStore } from '../../store/bot-store'
import { peopleFor } from '../../store/people-store'
import { AgentFace } from './AgentFace'
import { ShareAgentPage, useGuestAccounts } from './OwnAccounts'
import { InkButton, TextButton } from './Ink'
import { LimitRow, PersonLimitPage } from './PersonLimitPage'
import { SharePanel } from './SharePanel'
import './people.css'

const roleLevel = (r: Role) => levelName(r === 'member' ? 'work' : 'ask')

/**
 * The person view on the Mac: who they are, what they can use at which level (a tap changes it at once), Share an agent,
 * Activity in the more menu, and Remove with Undo. It replaces the Settings People page; Pause is gone.
 */
export function PersonSheet({ store, person: opened, userId, email, contacts, open, onClose }: { store: BotStore; person: Person; userId: string | null; email?: string | null; contacts?: readonly Contact[]; open: boolean; onClose: () => void }) {
  return (
    <Sheet className="settings-sheet" open={open} onClose={onClose} width={420}>
      {open ? <PersonSheetBody store={store} opened={opened} userId={userId} email={email} contacts={contacts} onDone={onClose} /> : null}
    </Sheet>
  )
}

export function PersonSheetBody({ store, opened, userId, email, contacts = [], onDone }: { store: BotStore; opened: Person; userId: string | null; email?: string | null; contacts?: readonly Contact[]; onDone: () => void }) {
  const people = peopleFor(store)
  useModel(people)
  // The rows follow the refreshed list, not the person as they were when the sheet opened.
  const person = people.people.find((p) => p.personId === opened.personId) ?? opened
  const [removing, setRemoving] = useState(false)
  const [view, setView] = useState<'person' | 'share' | 'activity' | 'limit' | 'name'>('person')
  // One agent this person has, on its own page.
  const [agentPage, setAgentPage] = useState<string | null>(null)
  const accounts = useGuestAccounts(store)
  useEffect(() => void people.loadLimit(opened.personId), [people, opened.personId])
  const cap = people.limits[opened.personId] ?? null
  const name = listedPersonName(person, contacts)
  const called = calledName(name)
  const agentName = (id: string) => store.roster.find((b) => b.hqAgent === id)?.name ?? id

  if (view === 'share' && userId) {
    return <SharePanel store={store} userId={userId} name={name} email={email} firstShare={Object.keys(person.agents).length === 0} onDone={() => { setView('person'); void people.load() }} />
  }
  if (agentPage) return <ShareAgentPage store={store} personId={person.personId} agent={agentPage} agentName={agentName(agentPage)} accounts={accounts} contacts={contacts} onBack={() => { setAgentPage(null); void accounts.load() }} />
  if (view === 'limit' && cap) return <PersonLimitPage store={store} personId={person.personId} name={name} cap={cap} onBack={() => setView('person')} />
  if (view === 'name') return <NameBody store={store} person={person} onBack={() => setView('person')} />
  if (view === 'activity') return <ActivityBody store={store} personId={person.personId} onBack={() => setView('person')} />

  const removedHere = people.removed?.personId === person.personId
  const gone = person.revoked || removedHere
  const agents = Object.entries(person.agents)
  const added = person.createdAt ? `Added ${new Date(person.createdAt).toLocaleDateString('en-GB', { day: 'numeric', month: 'short', ...(new Date(person.createdAt).getFullYear() === new Date().getFullYear() ? {} : { year: 'numeric' as const }) })}` : null
  return (
    <SheetPage>
      <ModalHeader
        title={name}
        trailing={
          <DropdownMenu title="More" className="people-more" items={() => [
            // Only a host that knows `setPersonName` sends `typedName` at all.
            ...(person.typedName !== undefined && !gone ? [{ title: 'Change name', icon: 'pencil', action: () => setView('name') }] : []),
            { title: 'Activity', icon: 'clock', action: () => { setView('activity'); void people.loadAudit(person.personId) } },
          ]}>
            <Icon name="ellipsis" size={16} />
          </DropdownMenu>
        }
      />
      <VStack gap={14} className="people-body">
        <div className="people-head">
          <PersonFace seed={person.userId ?? person.personId} sky={person.sky} name={name} size={56} />
          <HStack gap={6} align="baseline">
            <Text weight="semibold">{name}</Text>
            {person.typedName ? <Text size="footnote" tone="secondary">{person.typedName}</Text> : null}
          </HStack>
          {signedInLine(email) ? <Text size="footnote" tone="secondary">{signedInLine(email)}</Text> : null}
          {added ? <Text size="footnote" tone="secondary">{added}</Text> : null}
        </div>
        {gone ? (
          <VStack gap={8}>
            <Text size="callout" tone="secondary" role="status">{`${sentenceName(called)} was removed.`}</Text>
            <InkButton onClick={() => void people.restorePerson(person.personId)} disabled={people.busy}>Undo</InkButton>
          </VStack>
        ) : (
          <>
            {userId ? <InkButton onClick={() => setView('share')}>Share an agent</InkButton> : null}
            <VStack gap={2}>
              <Text size="caption" tone="secondary">Can use</Text>
              {agents.length === 0 ? <Text size="callout" tone="secondary">Chat kept, nothing shared</Text> : null}
              {agents.map(([agent, held]) => (
                <button key={agent} className="people-row" onClick={() => setAgentPage(agent)}>
                  <AgentFace agent={agent} size={28} />
                  <span className="people-row-text"><span className="people-row-name">{agentName(agent)}</span></span>
                  <span className="people-row-level">{agentRowLine(roleLevel(held), called, accounts.on(agent, person.personId))}</span>
                  <Icon name="chevron.right" size={12} color="var(--secondary)" />
                </button>
              ))}
            </VStack>
            {groupProjectRows(person).length ? (
              <VStack gap={2}>
                <Text size="caption" tone="secondary">Projects</Text>
                {groupProjectRows(person).map((r) => (
                  <HStack key={r.project} gap={8}>
                    <Text size="callout">{r.project}</Text>
                    <Spacer />
                    <Text size="footnote" tone="secondary">{r.via}</Text>
                  </HStack>
                ))}
              </VStack>
            ) : null}
            {cap ? <VStack gap={2}><LimitRow value={personCapLine(cap)} onOpen={() => setView('limit')} /></VStack> : null}
          </>
        )}
        {people.error ? <Text size="footnote" tone="danger">{people.error}</Text> : null}
        <HStack>
          <Spacer />
          {gone ? <TextButton onClick={onDone}>Done</TextButton> : <TextButton destructive onClick={() => setRemoving(true)}>{`Remove ${called}`}</TextButton>}
          <Spacer />
        </HStack>
      </VStack>
      <Dialog
        open={removing}
        title={`Remove ${called}?`}
        message={`${sentenceName(called)} stops using your agents and signs out of this computer. Memory and chats stay on this Mac. You can undo this.`}
        actions={[{ title: 'Remove', destructive: true, action: () => void people.removePerson(person.personId) }]}
        onClose={() => setRemoving(false)}
      />
    </SheetPage>
  )
}

/** The name the owner sees for this person. Their own account's name shows instead once they have one. */
function NameBody({ store, person, onBack }: { store: BotStore; person: Person; onBack: () => void }) {
  const people = peopleFor(store)
  useModel(people)
  const [name, setName] = useState(person.typedName ?? (person.name === UNNAMED_PERSON ? '' : person.name))
  const save = async () => {
    if (name.trim() && (await people.rename(person.personId, name.trim()))) onBack()
  }
  return (
    <SheetPage>
      <ModalHeader title="Change name" onClose={onBack} closeTitle="Back" />
      <form className="people-body people-name" onSubmit={(e) => { e.preventDefault(); void save() }}>
        <input className="people-name-field" value={name} onChange={(e) => setName(e.target.value)} aria-label="Name" maxLength={NAME_MAX} autoFocus />
        <Text size="footnote" tone="secondary">Only you see this name. Once they have a name of their own, that shows, with this one beside it here.</Text>
        {people.error ? <Text size="footnote" tone="danger">{people.error}</Text> : null}
        <InkButton onClick={() => void save()} disabled={people.busy || !name.trim()}>Save</InkButton>
      </form>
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
