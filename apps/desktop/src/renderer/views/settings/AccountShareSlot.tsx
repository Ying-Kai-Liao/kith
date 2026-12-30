import { useEffect, useState } from 'react'
import { contactName, listedPersonName } from '@shared/person-name'
import { ownersOwn } from '@shared/bot-guests'
import type { Contact } from '@shared/cloud-contract.gen'
import type { Person } from '@shared/people'
import { CardSection } from '../../components/Controls'
import { SkyPatch } from '../../components/kith/BotAvatar'
import { Sheet } from '../../components/Overlay'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import { useAccount } from '../../store/account'
import { botGuestsFor } from '../../store/bot-guests-store'
import { useApp } from '../../store/context'
import { peopleCloud } from '../../store/people-cloud'
import { peopleFor } from '../../store/people-store'
import { InkButton } from '../people/Ink'
import { AddPeopleSheet } from '../people/AddPeopleSheet'
import { PersonSheet } from '../people/PersonSheet'
import { SharePopover } from '../people/SharePanel'
import { InviteBotSheet, OwnBotsSection } from './BotGuestsView'

/** "Chat kept, nothing shared" for someone who has no agent of yours; else the agents they hold, as the designer words it. */
export function holdsLine(person: Person | null, agentName: (id: string) => string): string {
  const held = person ? Object.keys(person.agents) : []
  return held.length === 0 ? 'Chat kept, nothing shared' : `Has ${held.map(agentName).join(', ')}`
}

export interface PeopleRow {
  key: string
  name: string
  userId: string | null
  line: string
  onOpen?: () => void
}

/** The People card: a row per person, and Add people. Drawn alone by the dev gallery. */
export function PeopleCard({ rows, error, onAdd }: { rows: PeopleRow[]; error?: string | null; onAdd: () => void }) {
  return (
    <CardSection title="People" footer={error ?? undefined}>
      {rows.length === 0 ? <div className="settings-row"><Text tone="secondary">No one yet. Add people to share an agent.</Text></div> : null}
      {rows.map((r) => (
        <button key={r.key} className="settings-row" onClick={r.onOpen}>
          <SkyPatch id={r.userId ?? r.key} size={28} />
          <VStack grow className="settings-stack">
            <Text truncate>{r.name}</Text>
            <Text size="caption" tone="secondary">{r.line}</Text>
          </VStack>
        </button>
      ))}
      <div className="settings-row">
        <InkButton onClick={onAdd}>Add people</InkButton>
      </div>
    </CardSection>
  )
}

/**
 * The people of this account on the Account pane (sits between the problem cards and Your devices): everyone who has an
 * agent of yours or is a contact, Add people, the person view, and the owner's bots. Replaces Settings > People; the
 * owner's Mac only.
 */
export function AccountShareSlot() {
  const app = useApp()
  const account = useAccount()
  const local = app.local
  const people = useModel(local ? peopleFor(local) : null)
  const guests = useModel(local ? botGuestsFor(local) : null)
  const [contacts, setContacts] = useState<Contact[]>([])
  const [adding, setAdding] = useState(false)
  const [invitingBot, setInvitingBot] = useState(false)
  const [open, setOpen] = useState<{ person: Person; userId: string | null; email: string | null } | null>(null)
  const [sharing, setSharing] = useState<{ userId: string; name: string; email: string | null } | null>(null)
  const online = local?.connection.kind === 'online'
  useEffect(() => void (online && people ? people.load() : undefined), [online, people])
  // A host before bot guests answers "unknown method": everything about them hides, without an error.
  useEffect(() => void (online && guests ? guests.load() : undefined), [online, guests])
  useEffect(() => {
    if (!account.isSignedIn) return setContacts([])
    let live = true
    void peopleCloud.contacts().then((c) => live && setContacts(c), () => {})
    return () => { live = false }
  }, [account.isSignedIn, adding, sharing])
  if (!local || !local.isOwner || !online || people?.supported !== true) return null

  const agentName = (id: string) => local.roster.find((b) => b.hqAgent === id)?.name ?? id
  const liveContacts = contacts.filter((c) => c.live)
  const byUser = (userId: string | null | undefined) => (userId ? people!.people.find((p) => p.userId === userId) ?? null : null)
  // People with an account bound, or a contact's person; the rest (invited by link, not joined) are on the agent's Share.
  const rows: PeopleRow[] = [
    ...people!.people.filter((p) => p.joined || p.userId).map((p) => {
      const contact = liveContacts.find((c) => c.other.userId === p.userId) ?? null
      return { key: p.personId, name: listedPersonName(p, contacts), userId: p.userId ?? null, line: p.revoked ? 'Removed' : holdsLine(p, agentName), onOpen: () => setOpen({ person: p, userId: p.userId ?? null, email: contact?.other.email ?? null }) }
    }),
    ...liveContacts.filter((c) => !byUser(c.other.userId)).map((c) => ({
      key: c.contactId, name: contactName(c), userId: c.other.userId, line: holdsLine(null, agentName),
      onOpen: () => setSharing({ userId: c.other.userId, name: contactName(c), email: c.other.email ?? null }),
    })),
  ]
  return (
    <>
      <PeopleCard rows={rows} error={people?.error} onAdd={() => setAdding(true)} />
      {guests?.supported === true ? <OwnBotsSection store={local} bots={ownersOwn(guests.bots)} onInvite={() => setInvitingBot(true)} /> : null}
      <AddPeopleSheet open={adding} onClose={() => setAdding(false)} store={local} />
      <Sheet className="settings-sheet" open={invitingBot} onClose={() => setInvitingBot(false)} width={480}>
        {invitingBot ? <InviteBotSheet store={local} onDone={() => setInvitingBot(false)} /> : null}
      </Sheet>
      {open ? <PersonSheet store={local} person={open.person} userId={open.userId} email={open.email} contacts={contacts} open onClose={() => setOpen(null)} /> : null}
      {sharing ? <SharePopover store={local} userId={sharing.userId} name={sharing.name} email={sharing.email} firstShare open onClose={() => setSharing(null)} /> : null}
    </>
  )
}
