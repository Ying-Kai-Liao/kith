import { useEffect, useMemo, useState } from 'react'
import { botsOf } from '@shared/bot-guests'
import { closingRooms, joinNames } from '@shared/room-people'
import type { Person, Role } from '@shared/people'
import type { ProjectInfo } from '@shared/place-folders'
import { Button, CardSection, Switch } from '../../components/Controls'
import { Dialog, ModalHeader, Sheet, SheetPage } from '../../components/Overlay'
import { HStack, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import type { BotStore } from '../../store/bot-store'
import { botGuestsFor } from '../../store/bot-guests-store'
import { peopleFor } from '../../store/people-store'
import { BotList, ownerAgents } from '../settings/BotGuestsView'
import { AgentRoles } from '../settings/InviteSheet'
import { usePersonRooms } from '../thread/room-facts'
import { SharePanel } from './SharePanel'
import './people.css'

/**
 * The person view on the Mac: what this person can use and at which level, Share more, Activity, and Remove with Undo.
 * It replaces the Settings People page; Pause is gone (a paused person is "chat kept, nothing shared").
 */
export function PersonSheet({ store, person: opened, userId, email, open, onClose }: { store: BotStore; person: Person; userId: string | null; email?: string | null; open: boolean; onClose: () => void }) {
  return (
    <Sheet className="settings-sheet" open={open} onClose={onClose} width={440}>
      {open ? <PersonSheetBody store={store} opened={opened} userId={userId} email={email} onDone={onClose} /> : null}
    </Sheet>
  )
}

export function PersonSheetBody({ store, opened, userId, email, onDone }: { store: BotStore; opened: Person; userId: string | null; email?: string | null; onDone: () => void }) {
  const people = peopleFor(store)
  useModel(people)
  const guests = botGuestsFor(store)
  useModel(guests)
  // The toggles follow the refreshed list, not the person as they were when the sheet opened.
  const person = people.people.find((p) => p.personId === opened.personId) ?? opened
  const agents = useMemo(() => ownerAgents(store), [store])
  const [roles, setRoles] = useState<Record<string, Role>>(person.agents)
  const [projects, setProjects] = useState<string[]>(person.projects)
  const [available, setAvailable] = useState<ProjectInfo[]>([])
  const [saved, setSaved] = useState(false)
  const [removing, setRemoving] = useState(false)
  const [view, setView] = useState<'person' | 'share' | 'activity'>('person')
  const inRooms = usePersonRooms(store, person.personId)
  const closing = closingRooms(person, roles, inRooms)
  useEffect(() => {
    void store.projects().then((r) => setAvailable(r.projects), () => {})
  }, [store])
  const save = async () => setSaved(await people.setAccess(person.personId, roles, projects))

  if (view === 'share' && userId) {
    return <SharePanel store={store} userId={userId} name={person.name} email={email} firstShare={Object.keys(person.agents).length === 0} onDone={() => { setView('person'); void people.load() }} />
  }
  if (view === 'activity') {
    return <ActivityBody store={store} personId={person.personId} onBack={() => setView('person')} />
  }
  const removedHere = people.removed?.personId === person.personId
  return (
    <SheetPage>
      <ModalHeader title={person.name} subtitle={person.revoked ? 'Removed' : 'What they can use'} />
      <VStack gap={14} className="settings-invite-body">
        {person.revoked || removedHere ? (
          <div className="people-note" role="status">
            <span>{`${person.name} was removed.`}</span>
            <Button kind="secondary" onClick={() => void people.restorePerson(person.personId)} disabled={people.busy}>Undo</Button>
          </div>
        ) : (
          <>
            <AgentRoles agents={agents} value={roles} onChange={(r) => { setRoles(r); setSaved(false) }} />
            {closing.map((c) => (
              <Text key={c.room} size="footnote" tone="text">
                {person.name} is in {c.name}. Without {joinNames(c.lost.map((a) => a.name))}, {c.name} closes for {person.name} and {joinNames(c.lost.map((a) => a.name))} {c.lost.length === 1 ? 'stops' : 'stop'} answering there.
              </Text>
            ))}
            {available.length > 0 ? (
              <VStack gap={6}>
                <Text size="caption" tone="secondary">Shared projects</Text>
                {available.map((p) => (
                  <Switch key={p.id} on={projects.includes(p.id)} onChange={(on) => { setProjects(on ? [...projects, p.id] : projects.filter((x) => x !== p.id)); setSaved(false) }}>
                    {p.id}
                  </Switch>
                ))}
              </VStack>
            ) : null}
            {guests.supported === true ? (
              <CardSection title={`${person.name}'s bots`} footer={`New bots ${person.name} invites start without waiting for you. Turning this on also allows any waiting now.`}>
                <div className="settings-row">
                  <Switch on={person.autoBots} disabled={guests.working.has(person.personId)} onChange={(on) => void guests.setAutoAllow(person.personId, on)}>{`Always allow ${person.name}'s bots`}</Switch>
                </div>
                {botsOf(guests.bots, person.personId).length === 0 ? <div className="settings-row"><Text tone="secondary">No bots yet.</Text></div> : <BotList store={store} bots={botsOf(guests.bots, person.personId)} view="owner" />}
              </CardSection>
            ) : null}
          </>
        )}
        {people.error ? <Text size="footnote" tone="danger">{people.error}</Text> : null}
        {guests.error ? <Text size="footnote" tone="danger">{guests.error}</Text> : null}
        <HStack gap={8}>
          {userId && !person.revoked ? <Button kind="secondary" onClick={() => setView('share')}>{`Share with ${person.name}`}</Button> : null}
          <Button kind="secondary" onClick={() => { setView('activity'); void people.loadAudit(person.personId) }}>Activity</Button>
          {!person.revoked && !removedHere ? <Button kind="secondary" onClick={() => setRemoving(true)}>Remove</Button> : null}
          <Spacer />
          {!person.revoked && !removedHere ? <Text size="footnote" tone="secondary">{saved ? 'Saved' : ''}</Text> : null}
          {!person.revoked && !removedHere ? <Button onClick={() => void save()} disabled={people.busy}>Save</Button> : <Button kind="secondary" onClick={onDone}>Done</Button>}
        </HStack>
      </VStack>
      <Dialog
        open={removing}
        title={`Remove ${person.name}?`}
        message={`${person.name} stops using your agents and their devices are signed out of this computer. Memory and chats stay on this Mac. You can undo this.`}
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
        <HStack>
          <Spacer />
          <Button kind="secondary" onClick={onBack}>Back</Button>
        </HStack>
      </VStack>
    </SheetPage>
  )
}
