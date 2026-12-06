import { useEffect, useState } from 'react'
import type { Contact } from '@shared/cloud-contract.gen'
import type { Person } from '@shared/people'
import { Button, CardSection } from '../../components/Controls'
import { SkyPatch } from '../../components/kith/BotAvatar'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import { useAccount } from '../../store/account'
import { useApp } from '../../store/context'
import { peopleCloud } from '../../store/people-cloud'
import { peopleFor } from '../../store/people-store'
import { AddPeopleSheet } from '../people/AddPeopleSheet'
import { PersonSheet } from '../people/PersonSheet'
import { SharePopover } from '../people/SharePanel'

/** "Chat kept, nothing shared" for someone who has no agent of yours; else the agents they hold, as the designer words it. */
export function holdsLine(person: Person | null, agentName: (id: string) => string): string {
  const held = person ? Object.keys(person.agents) : []
  return held.length === 0 ? 'Chat kept, nothing shared' : `Has ${held.map(agentName).join(', ')}`
}

const nameOfContact = (c: Contact) => c.other.name?.trim() || c.other.email?.split('@')[0] || 'Contact'

/**
 * The people of this account on the Account pane (sits between the problem cards and Your devices): everyone who has an
 * agent of yours or is a contact, Add people, and the person view. Replaces Settings > People; the owner's Mac only.
 */
export function AccountShareSlot() {
  const app = useApp()
  const account = useAccount()
  const local = app.local
  const people = useModel(local ? peopleFor(local) : null)
  const [contacts, setContacts] = useState<Contact[]>([])
  const [adding, setAdding] = useState(false)
  const [open, setOpen] = useState<{ person: Person; userId: string | null; email: string | null } | null>(null)
  const [sharing, setSharing] = useState<{ userId: string; name: string; email: string | null } | null>(null)
  const online = local?.connection.kind === 'online'
  useEffect(() => void (online && people ? people.load() : undefined), [online, people])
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
  const rows = [
    ...people!.people.filter((p) => p.joined || p.userId).map((p) => ({ key: p.personId, person: p, contact: liveContacts.find((c) => c.other.userId === p.userId) ?? null })),
    ...liveContacts.filter((c) => !byUser(c.other.userId)).map((c) => ({ key: c.contactId, person: null, contact: c })),
  ]
  return (
    <CardSection title="People" footer={people?.error ?? undefined}>
      {rows.length === 0 ? <div className="settings-row"><Text tone="secondary">No one yet. Add people to share an agent.</Text></div> : null}
      {rows.map(({ key, person, contact }) => {
        const name = person?.name ?? (contact ? nameOfContact(contact) : 'Contact')
        const userId = person?.userId ?? contact?.other.userId ?? null
        return (
          <button
            key={key}
            className="settings-row"
            onClick={() => (person ? setOpen({ person, userId, email: contact?.other.email ?? null }) : userId && setSharing({ userId, name, email: contact?.other.email ?? null }))}
          >
            <SkyPatch id={userId ?? key} size={28} />
            <VStack grow className="settings-stack">
              <Text truncate>{name}</Text>
              <Text size="caption" tone="secondary">{person?.revoked ? 'Removed' : holdsLine(person, agentName)}</Text>
            </VStack>
          </button>
        )
      })}
      <div className="settings-row">
        <Button onClick={() => setAdding(true)}>Add people</Button>
      </div>
      <AddPeopleSheet open={adding} onClose={() => setAdding(false)} store={local} />
      {open ? <PersonSheet store={local} person={open.person} userId={open.userId} email={open.email} open onClose={() => setOpen(null)} /> : null}
      {sharing ? <SharePopover store={local} userId={sharing.userId} name={sharing.name} email={sharing.email} firstShare open onClose={() => setSharing(null)} /> : null}
    </CardSection>
  )
}
