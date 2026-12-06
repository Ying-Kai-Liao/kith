import { useEffect, useMemo, useState } from 'react'
import { invitesOnly, openInvitesFor, sharedWith } from '@shared/agent-share'
import type { Contact } from '@shared/cloud-contract.gen'
import type { ShareLevel } from '@shared/host-contract.gen'
import { isGroup, type Bot } from '@shared/models'
import type { CreatedInvite, Person } from '@shared/people'
import { addBackLabel, levelMeaning, levelName, removedLine, signedInLine } from '@shared/people-share'
import { Button, CardSection, SegmentedChoice } from '../components/Controls'
import { Icon } from '../components/Icon'
import { SkyPatch } from '../components/kith/BotAvatar'
import { Dialog, ModalHeader, Sheet, SheetPage } from '../components/Overlay'
import { HStack, Spacer, VStack } from '../components/Stack'
import { Text } from '../components/Text'
import { useModel } from '../lib/observable'
import type { BotStore } from '../store/bot-store'
import { botGuestsFor } from '../store/bot-guests-store'
import { peopleCloud, shareDepsFor } from '../store/people-cloud'
import { peopleFor } from '../store/people-store'
import { ShareModel } from '../store/share-agents'
import { QrImage } from './people/QrImage'
import { InviteBotSheet } from './settings/BotGuestsView'
import { inviteLife } from './settings/InviteSheet'
import './settings/settings.css'
import './people/people.css'
import { OwnerSpendRow, PeopleLimits, PersonBar, spendLine, useAgentPeople } from './usage/PeopleBudgets'

/**
 * Whether the Share action shows for a bot: the owner of a connected computer whose host knows people,
 * on a single agent's chat. Loads the people list once so an old host hides it.
 */
export function useCanShareAgent(store: BotStore, bot: Bot | null | undefined): boolean {
  const people = peopleFor(store)
  useModel(people)
  const eligible = shareEligible(store, bot)
  useEffect(() => {
    if (eligible && people.supported === null) void people.load()
  }, [eligible, people])
  return eligible && people.supported !== false
}

/** The checks that need no host answer: owner, connected, one agent's chat. */
function shareEligible(store: BotStore, bot: Bot | null | undefined): bot is Bot {
  return store.connection.kind === 'online' && store.isOwner && !!bot && !isGroup(bot) && !!bot.hqAgent
}

/** For a menu built outside a hook: eligible and the host hasn't said it lacks people. */
export function canShareAgent(store: BotStore, bot: Bot): boolean {
  return shareEligible(store, bot) && peopleFor(store).supported !== false
}

const LEVELS: { id: ShareLevel; label: string }[] = [
  { id: 'ask', label: levelName('ask') },
  { id: 'work', label: levelName('work') },
]

/** "Share <agent>": a row of faces (Someone new first, then every contact), then the level and who has it. */
export function ShareAgentSheet({ store, bot, open, onClose }: { store: BotStore; bot: Bot; open: boolean; onClose: () => void }) {
  return (
    <Sheet className="settings-sheet" open={open} onClose={onClose} width={480}>
      {open ? <ShareAgentBody store={store} agent={bot.hqAgent ?? ''} name={bot.name} /> : null}
    </Sheet>
  )
}

/** A face of the row. `userId` is null for Someone new. */
export interface Face {
  key: string
  userId: string | null
  name: string
  email: string | null
  note: 'Has it' | 'Removed' | null
}

const nameOfContact = (c: Contact) => c.other.name?.trim() || c.other.email?.split('@')[0] || 'Contact'

/** Someone new first, then every live contact whoever added whom, then the ones the owner removed. A face says "Has it" or "Removed". */
export function facesFor(contacts: Contact[], people: Person[], agent: string): Face[] {
  const faces = contacts
    .filter((c) => c.live || c.endedBy === 'me')
    .map((c): Face => {
      const person = people.find((p) => p.userId === c.other.userId)
      const removed = !c.live || person?.revoked === true
      return { key: c.contactId, userId: c.other.userId, name: nameOfContact(c), email: c.other.email ?? null, note: removed ? 'Removed' : person && agent in person.agents ? 'Has it' : null }
    })
    .sort((a, b) => Number(a.note === 'Removed') - Number(b.note === 'Removed') || a.name.localeCompare(b.name))
  return [{ key: 'new', userId: null, name: 'Someone new', email: null, note: null }, ...faces]
}

/** The row of faces: Someone new first, then every contact. Press a face to pick it, again to put it down. */
export function FacesRow({ faces, pick, onPick }: { faces: Face[]; pick: string | null; onPick: (key: string | null) => void }) {
  return (
    <div className="people-faces" role="group" aria-label="Who to share with">
      {faces.map((f) => (
        <button key={f.key} className="people-face" aria-pressed={pick === f.key} onClick={() => onPick(pick === f.key ? null : f.key)}>
          {f.userId ? <SkyPatch id={f.userId} size={40} /> : <span className="people-someone"><Icon name="plus" size={16} /></span>}
          <span className="people-face-name">{f.name}</span>
          {f.note ? <span className="people-face-note">{f.note}</span> : null}
        </button>
      ))}
    </div>
  )
}

/** The level line and "Share with <name>" for one picked contact, and the way back when the owner had removed them. */
export function ShareToContact({ share, name, onShared }: { share: ShareModel; name: string; onShared?: () => void }) {
  useModel(share)
  const phase = share.phase
  return (
    <VStack gap={8}>
      <VStack gap={6} className="people-level">
        <SegmentedChoice<ShareLevel> selection={share.level} options={LEVELS} onChange={(l) => share.setLevel(l)} />
        <Text size="footnote" tone="secondary">{levelMeaning(share.level)}</Text>
      </VStack>
      {phase.kind === 'removed' ? (
        <div className="people-note" role="status">
          <span>{removedLine(name)}</span>
          {phase.canAddBack ? <Button kind="secondary" onClick={() => void share.addBack().then(onShared)} disabled={phase.working}>{addBackLabel(name)}</Button> : null}
        </div>
      ) : null}
      {phase.kind === 'failed' ? <Text size="footnote" tone="secondary" role="status">{phase.text}</Text> : null}
      {phase.kind === 'shared' ? <Text size="footnote" tone="secondary" role="status">{phase.result.sent ? `Shared with ${name}.` : `Shared with ${name}. The card sends when the cloud is reachable.`}</Text> : null}
      <HStack>
        <Spacer />
        <Button onClick={() => void share.share().then(onShared)} disabled={share.busy || phase.kind === 'shared'}>{share.busy ? 'Sharing…' : `Share with ${name}`}</Button>
      </HStack>
    </VStack>
  )
}

function ShareAgentBody({ store, agent, name }: { store: BotStore; agent: string; name: string }) {
  const people = peopleFor(store)
  useModel(people)
  const [contacts, setContacts] = useState<Contact[]>([])
  const [pick, setPick] = useState<string | null>(null)
  const [made, setMade] = useState<CreatedInvite | null>(null)
  const [making, setMaking] = useState(false)
  const [makeError, setMakeError] = useState<string | null>(null)
  const [removing, setRemoving] = useState<Person | null>(null)
  const [invitingBot, setInvitingBot] = useState(false)
  const guests = botGuestsFor(store)
  useModel(guests)
  // What each holder spent here this month and their limit (owner only; nothing shows without it).
  const spend = useAgentPeople(store, agent)
  useEffect(() => {
    people.notice = null
    void people.load()
    void guests.load()
    void peopleCloud.contacts().then(setContacts, () => {})
  }, [people, guests])

  const now = Date.now()
  const holders = sharedWith(people.people, agent)
  const open = openInvitesFor(people.invites, agent, now)
  const pending = invitesOnly(open, holders)
  const nameOf = (id: string) => people.people.find((p) => p.personId === id)?.name ?? id
  const faces = useMemo(() => facesFor(contacts, people.people, agent), [contacts, people.people, agent])
  const face = faces.find((f) => f.key === pick) ?? null

  // One share model per picked contact; a different face is a different share.
  const share = useMemo(() => (face?.userId ? new ShareModel(shareDepsFor(store), face.userId, [agent]) : null), [store, face?.userId, agent])
  useModel(share)

  const makeLink = async () => {
    if (making) return
    setMaking(true)
    setMakeError(null)
    try {
      const invite = await (await store.ready()).createSomeoneNewInvite(agent)
      setMade(invite)
      void people.load()
    } catch (e) {
      setMakeError(e instanceof Error ? e.message : "Couldn't make the link. Try again.")
    } finally {
      setMaking(false)
    }
  }

  // The form with this agent ticked; Done comes back here.
  if (invitingBot) return <InviteBotSheet store={store} preset={[agent]} onDone={() => setInvitingBot(false)} />

  if (made) {
    return (
      <SheetPage>
        <ModalHeader title={`Share ${name}`} subtitle="Link ready" />
        <SomeoneNewLink invite={made} onDone={() => { setMade(null); setPick(null) }} />
      </SheetPage>
    )
  }

  // The first share to this person: the sign-in email shows under the name, only until then.
  const firstShare = !!face?.userId && !people.people.some((p) => p.userId === face.userId && Object.keys(p.agents).length > 0)
  return (
    <SheetPage>
      <ModalHeader title={`Share ${name}`} subtitle={face?.userId && firstShare ? (signedInLine(face.email) ?? undefined) : undefined} />
      <VStack gap={14} className="settings-invite-body">
        <FacesRow faces={faces} pick={pick} onPick={setPick} />

        {face && !face.userId ? (
          <VStack gap={8}>
            <Text size="footnote" tone="secondary">{`A link for someone you haven't added yet. They get ${name} at ${levelName('ask')}.`}</Text>
            {makeError ? <Text size="footnote" tone="danger">{makeError}</Text> : null}
            <HStack>
              <Spacer />
              <Button onClick={() => void makeLink()} disabled={making}>{making ? 'Making…' : 'Make a link'}</Button>
            </HStack>
          </VStack>
        ) : null}

        {face?.userId && share ? <ShareToContact share={share} name={face.name} onShared={() => void people.load()} /> : null}

        <VStack gap={6}>
          <Text size="caption" tone="secondary">{`Has ${name}`}</Text>
          <CardSection footer={holders.length === 0 && pending.length === 0 ? `No one has ${name} yet.` : undefined}>
            {spend.people ? <OwnerSpendRow people={spend.people} /> : null}
            {holders.map(({ person, role: held }) => (
              <div key={person.personId} className="settings-row">
                <SkyPatch id={person.userId ?? person.personId} size={26} />
                <VStack grow className="settings-stack">
                  <Text truncate>{person.name}</Text>
                  <Text size="caption" tone="secondary">{[spendLine(spend.people, person.personId), levelName(held === 'member' ? 'work' : 'ask'), person.joined ? null : 'Waiting to join'].filter(Boolean).join(' · ')}</Text>
                  <PersonBar store={store} agent={agent} people={spend.people} personId={person.personId} />
                </VStack>
                <Button kind="secondary" onClick={() => setRemoving(person)} disabled={people.busy}>Stop sharing</Button>
              </div>
            ))}
            {pending.map((invite) => (
              <div key={invite.inviteId} className="settings-row">
                <Icon name="link" size={20} color="var(--secondary)" />
                <VStack grow className="settings-stack">
                  <Text truncate>{nameOf(invite.personId)}</Text>
                  <Text size="caption" tone="secondary">{levelName(invite.agents[agent] === 'member' ? 'work' : 'ask')} · Link not used yet</Text>
                </VStack>
                <Button kind="secondary" onClick={() => void people.revokeInvite(invite.inviteId)} disabled={people.busy}>Cancel</Button>
              </div>
            ))}
          </CardSection>
        </VStack>

        <PeopleLimits holders={holders.map(({ person }) => ({ personId: person.personId, name: person.name }))} people={spend.people} setBudget={spend.setBudget} />
        {spend.error ? <Text size="caption" tone="danger">{spend.error}</Text> : null}

        {guests.supported === true ? (
          <VStack gap={8}>
            <Text size="caption" tone="secondary">Bots</Text>
            <HStack>
              <Button kind="secondary" onClick={() => setInvitingBot(true)}>Invite a bot…</Button>
            </HStack>
            <Text size="footnote" tone="secondary">{`A bot from Grok or another app can ask ${name} for you. It never acts as you.`}</Text>
          </VStack>
        ) : null}
        {people.error ? <Text size="footnote" tone="danger">{people.error}</Text> : null}
        {people.notice ? <Text size="footnote" tone="secondary">{people.notice}</Text> : null}
      </VStack>
      <Dialog
        open={removing !== null}
        title={`Stop sharing ${name} with ${removing?.name ?? 'this person'}?`}
        message={`${removing?.name ?? 'They'} can't use ${name} any more. Anything else shared with ${removing?.name ?? 'them'} stays.`}
        actions={[{ title: 'Stop sharing', destructive: true, action: () => removing && void people.removeAgent(removing, agent) }]}
        onClose={() => setRemoving(null)}
      />
    </SheetPage>
  )
}

/** Someone new's link: the /i/ link as a QR, Share link and Copy, and how long it works. */
function SomeoneNewLink({ invite, onDone }: { invite: CreatedInvite; onDone: () => void }) {
  const [copied, setCopied] = useState(false)
  return (
    <VStack gap={12} align="center" className="settings-invite-body">
      <QrImage value={invite.link} label="Invite QR code" size={180} />
      <HStack gap={8}>
        {/* Electron has no share sheet; the mail composer takes the link. The link stays out of any log. */}
        <Button onClick={() => window.kith.app.openExternal(`mailto:?body=${encodeURIComponent(invite.link)}`)}>Share link</Button>
        <Button kind="secondary" onClick={() => { window.kith.app.copy(invite.link); setCopied(true) }}>{copied ? 'Copied' : 'Copy'}</Button>
      </HStack>
      <Text size="callout" tone="secondary" className="settings-centered">{inviteLife(invite.expiresAt, Date.now())}</Text>
      <HStack>
        <Spacer />
        <Button kind="secondary" onClick={onDone}>Done</Button>
      </HStack>
    </VStack>
  )
}
