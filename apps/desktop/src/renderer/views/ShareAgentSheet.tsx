import { useEffect, useMemo, useState } from 'react'
import { PersonFace } from '../components/kith/PersonFace'
import { calledName, contactName, listedPersonName, shownName } from '@shared/person-name'
import { agentInviteEmail, invitesOnly, openInvitesFor, sharedWith } from '@shared/agent-share'
import type { Contact } from '@shared/cloud-contract.gen'
import { isGroup, type Bot } from '@shared/models'
import type { CreatedInvite, PendingInvite, Person, Role } from '@shared/people'
import { levelMeaning, levelName, signedInLine } from '@shared/people-share'
import { Icon } from '../components/Icon'
import { ModalHeader, Sheet, SheetPage } from '../components/Overlay'
import { VStack } from '../components/Stack'
import { Text } from '../components/Text'
import { useModel } from '../lib/observable'
import type { BotStore } from '../store/bot-store'
import type { GuestRoutinesModel } from '../store/guest-routines'
import { peopleCloud, shareDepsFor } from '../store/people-cloud'
import { peopleFor } from '../store/people-store'
import { ShareModel } from '../store/share-agents'
import { ChoiceSheet, type Choice } from './people/ChoiceSheet'
import { InkButton, LevelLine, TextButton } from './people/Ink'
import { QrImage } from './people/QrImage'
import { OwnAccountsFoot, OwnAccountsSwitch, ShareAgentPage } from './people/OwnAccounts'
import { ShareRoutines, useGuestRoutines } from './people/Routines'
import { ShareFoot, ShareNote } from './people/SharePanel'
import { inviteLife } from './settings/InviteSheet'
import './settings/settings.css'
import './people/people.css'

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

/** Someone new first, then every live contact whoever added whom, then the ones the owner removed. A face says "Has it" or "Removed". */
export function facesFor(contacts: Contact[], people: Person[], agent: string): Face[] {
  const faces = contacts
    .filter((c) => c.live || c.endedBy === 'me')
    .map((c): Face => {
      const person = people.find((p) => p.userId === c.other.userId)
      const removed = !c.live || person?.revoked === true
      return { key: c.contactId, userId: c.other.userId, name: contactName(c), email: c.other.email ?? null, note: removed ? 'Removed' : person && agent in person.agents ? 'Has it' : null }
    })
    .sort((a, b) => Number(a.note === 'Removed') - Number(b.note === 'Removed') || a.name.localeCompare(b.name))
  return [{ key: 'new', userId: null, name: 'Someone new', email: null, note: null }, ...faces]
}

/** The row of faces: Someone new first, then every contact. The picked face has an ink ring with a tick. */
export function FacesRow({ faces, pick, onPick }: { faces: Face[]; pick: string | null; onPick: (key: string | null) => void }) {
  return (
    <div className="people-faces" role="group" aria-label="Who to share with">
      {faces.map((f) => (
        <button key={f.key} className="people-face" aria-pressed={pick === f.key} onClick={() => onPick(pick === f.key ? null : f.key)}>
          <span className={pick === f.key ? 'people-ring' : undefined}>
            {f.userId ? <PersonFace seed={f.userId} name={f.name} size={40} /> : <span className="people-someone"><Icon name="plus" size={16} /></span>}
            {pick === f.key ? <span className="people-ring-tick"><Icon name="checkmark" size={10} weight="semibold" /></span> : null}
          </span>
          <span className="people-face-name">{f.name}</span>
          {f.note ? <span className="people-face-note">{f.note}</span> : null}
        </button>
      ))}
    </div>
  )
}

/** The level line and "Share with <name>" for one picked contact; "Add <name> back" takes the button's place after the host's refusal. */
export function ShareToContact({ share, name, accounts, routines, onShared }: { share: ShareModel; name: string; /** Where the accounts switch's footer names the agent and the computer; without it (or a host that has no switch) no row shows. */ accounts?: { agent: string; computer: string }; /** The routines switch; `person` is who this contact is on the computer, null for nobody yet, undefined until that has been read. */ routines?: { model: GuestRoutinesModel; person: Person | null | undefined }; onShared?: () => void }) {
  useModel(share)
  const called = calledName(name)
  return (
    <VStack gap={8}>
      <LevelLine level={share.level} meaning={levelMeaning(share.level, called)} onChange={(l) => share.setLevel(l)} disabled={share.busy} />
      {accounts && routines ? <ShareRoutines share={share} model={routines.model} person={routines.person} agent={share.agents[0] ?? ''} name={called} computer={accounts.computer} /> : null}
      {accounts && share.canOwnAccounts ? (
        <>
          <OwnAccountsSwitch userId={share.userId} name={called} on={share.ownAccounts} disabled={share.busy || share.switching} onChange={(on) => share.setOwnAccounts(on)} />
          {share.ownAccounts ? <OwnAccountsFoot name={called} agent={accounts.agent} computer={accounts.computer} /> : null}
        </>
      ) : null}
      <ShareNote share={share} name={called} />
      <ShareFoot share={share} name={called} label={`Share with ${called}`} />
      {share.phase.kind === 'shared' ? <TextButton onClick={() => onShared?.()}>Done</TextButton> : null}
    </VStack>
  )
}

const roleLevel = (r: Role) => levelName(r === 'member' ? 'work' : 'ask')

/** "Has <agent>" rows: face, name, level and a chevron; a pending link says it isn't used yet. A tap is the caller's. */
export function HasRows({ holders, pending, onHolder, contacts = [] }: { contacts?: readonly Contact[]; holders: { person: Person; role: Role }[]; pending: { key: string; name: string; role: Role; onOpen: () => void }[]; onHolder: (person: Person, held: Role) => void }) {
  return (
    <>
      {holders.map(({ person, role: held }) => (
        <button key={person.personId} className="people-row" onClick={() => onHolder(person, held)}>
          <PersonFace seed={person.userId ?? person.personId} sky={person.sky} name={listedPersonName(person, contacts)} size={28} />
          <span className="people-row-text"><span className="people-row-name">{listedPersonName(person, contacts)}</span></span>
          <span className="people-row-level">{roleLevel(held)}</span>
          <Icon name="chevron.right" size={12} color="var(--secondary)" />
        </button>
      ))}
      {pending.map((p) => (
        <button key={p.key} className="people-row" onClick={p.onOpen}>
          <Icon name="link" size={20} color="var(--secondary)" />
          <span className="people-row-text">
            <span className="people-row-name">{p.name}</span>
            <span className="people-row-sub">Link not used yet</span>
          </span>
          <span className="people-row-level">{roleLevel(p.role)}</span>
          <Icon name="chevron.right" size={12} color="var(--secondary)" />
        </button>
      ))}
    </>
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
  const [choosing, setChoosing] = useState<{ title: string; choices: Choice[] } | null>(null)
  // One person's share of this agent, on its own page.
  const [page, setPage] = useState<string | null>(null)
  // Whether someone already has the agent decides what the routines switch shows, so it waits for this open's read.
  const [peopleRead, setPeopleRead] = useState(false)
  const routines = useGuestRoutines(store, agent)
  useEffect(() => {
    people.notice = null
    void people.load().then(() => setPeopleRead(true))
    void peopleCloud.contacts().then(setContacts, () => {})
  }, [people])

  const now = Date.now()
  const holders = sharedWith(people.people, agent)
  const open = openInvitesFor(people.invites, agent, now)
  const pending = invitesOnly(open, holders)
  const nameOf = (id: string) => {
    const person = people.people.find((p) => p.personId === id)
    return person ? listedPersonName(person, contacts) : shownName(undefined)
  }
  const faces = useMemo(() => facesFor(contacts, people.people, agent), [contacts, people.people, agent])
  const face = faces.find((f) => f.key === pick) ?? null

  // One share model per picked contact; a different face is a different share.
  const share = useMemo(() => (face?.userId ? new ShareModel(shareDepsFor(store), face.userId, [agent]) : null), [store, face?.userId, agent])

  const makeLink = async () => {
    if (making) return
    setMaking(true)
    setMakeError(null)
    try {
      setMade(await (await store.ready()).createSomeoneNewInvite(agent))
      void people.load()
    } catch (e) {
      setMakeError(e instanceof Error ? e.message : "Couldn't make the link. Try again.")
    } finally {
      setMaking(false)
    }
  }

  const inviteChoices = (invite: PendingInvite): Choice[] => [{ label: 'Cancel link', destructive: true, action: () => void people.revokeInvite(invite.inviteId) }]

  if (page) return <ShareAgentPage store={store} personId={page} agent={agent} agentName={name} contacts={contacts} onBack={() => { routines.forget(); setPage(null); void people.load() }} />

  if (made) {
    return (
      <SheetPage>
        <ModalHeader title={`Share ${name}`} subtitle="Link ready" />
        <SomeoneNewLink agent={name} invite={made} onDone={() => { setMade(null); setPick(null) }} />
      </SheetPage>
    )
  }

  // The first share to this person: the sign-in email shows under the name, only until then.
  const firstShare = !!face?.userId && !people.people.some((p) => p.userId === face.userId && Object.keys(p.agents).length > 0)
  return (
    <SheetPage>
      <ModalHeader title={`Share ${name}`} subtitle={face?.userId && firstShare ? (signedInLine(face.email) ?? undefined) : undefined} />
      <VStack gap={14} className="people-body">
        <FacesRow faces={faces} pick={pick} onPick={setPick} />

        {face && !face.userId ? (
          <VStack gap={8}>
            <Text size="footnote" tone="secondary">{`A link for someone you haven't added yet. Gets ${name} at ${levelName('ask')}.`}</Text>
            {makeError ? <Text size="footnote" tone="danger">{makeError}</Text> : null}
            <InkButton onClick={() => void makeLink()} disabled={making}>{making ? 'Making…' : 'Make a link'}</InkButton>
          </VStack>
        ) : null}

        {face?.userId && share ? <ShareToContact share={share} name={face.name} accounts={{ agent: name, computer: store.hostName }} routines={{ model: routines, person: peopleRead && people.supported ? (people.people.find((p) => p.userId === face.userId) ?? null) : undefined }} onShared={() => void people.load()} /> : null}

        <VStack gap={2}>
          <Text size="caption" tone="secondary">{`Has ${name}`}</Text>
          {holders.length === 0 && pending.length === 0 ? <Text size="callout" tone="secondary">{`No one has ${name} yet.`}</Text> : null}
          <HasRows
            contacts={contacts}
            holders={holders}
            pending={pending.map((i) => ({ key: i.inviteId, name: nameOf(i.personId), role: i.agents[agent] ?? 'guest', onOpen: () => setChoosing({ title: 'Link not used yet', choices: inviteChoices(i) }) }))}
            onHolder={(person) => setPage(person.personId)}
          />
        </VStack>
        {people.error ? <Text size="footnote" tone="danger">{people.error}</Text> : null}
        {people.notice ? <Text size="footnote" tone="secondary">{people.notice}</Text> : null}
      </VStack>
      <ChoiceSheet open={choosing !== null} title={choosing?.title ?? ''} choices={choosing?.choices ?? []} onClose={() => setChoosing(null)} />
    </SheetPage>
  )
}

/** Someone new's link: the /i/ link as a QR, email draft and Copy, and how long it works. */
export function SomeoneNewLink({ agent, invite, onDone }: { agent: string; invite: CreatedInvite; onDone: () => void }) {
  const [copied, setCopied] = useState(false)
  return (
    <VStack gap={12} align="center" className="people-body">
      <QrImage value={invite.link} label="Invite QR code" size={180} />
      <Text size="callout" tone="secondary" className="settings-centered">Share privately with one person. They can ask {agent} questions.</Text>
      <InkButton onClick={() => window.kith.app.openExternal(agentInviteEmail(agent, invite.link))}>Invite by email</InkButton>
      <TextButton onClick={() => { window.kith.app.copy(invite.link); setCopied(true) }}>{copied ? 'Copied' : 'Copy link'}</TextButton>
      <Text size="callout" tone="secondary" className="settings-centered">{inviteLife(invite.expiresAt, Date.now())}</Text>
      <TextButton onClick={onDone}>Done</TextButton>
    </VStack>
  )
}
