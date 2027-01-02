import { useState } from 'react'
import type { Bot } from '@shared/models'
import { cancelInviteConfirm, cantUseLine, earlier, giveLabel, inTheRoom, invitedRows, joinNames, missingFor, removeConfirm, type InvitedRow, type NeedsKaiRow } from '@shared/room-people'
import type { Person } from '@shared/people'
import { Dialog } from '../../components/Overlay'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { useRoomFacts } from './room-facts'
import { calledName, ownerName, sentenceName } from '@shared/person-name'
import { HStack } from '../../components/Stack'
import { useAccount } from '../../store/account'
import { useGroupFaces } from './people/people-chat'
import { PersonRow } from './people/PersonRow'
import { FaceButton } from './people/ProfileCard'
import './room-people.css'

/** What the Add sheet opens on: a person to give agents to (needs-you row, Invite again) or add. */
export interface PersonPreset {
  personId?: string
  /** Give the missing agents only; the person is in the room already. */
  giveOnly?: boolean
  /** Open "Invite someone new" (Invite again opens it with the person picked). */
  invite?: boolean
}

const INVITED = 'Invited by you'

const hoursAgo = (ms: number) => {
  const h = Math.max(1, Math.round((Date.now() - ms) / 3_600_000))
  return h >= 48 ? `Seen ${Math.round(h / 24)} d ago` : `Seen ${h} h ago`
}

/** "Active now", "Seen 2 h ago"; nothing when no device was ever seen. */
export function seenLine(person: Person): string | null {
  if (person.devices.some((d) => d.connected)) return 'Active now'
  const last = Math.max(0, ...person.devices.map((d) => d.lastSeenAt ?? 0))
  return last ? hoursAgo(last) : null
}

/**
 * Room info › People (SPEC §1). Needs-you rows first, then Kai, people in the room, invited, and a collapsed "Earlier".
 * Hidden while the host's `rooms.people` setting is off: then only the owner's own row shows, as before.
 */
export function RoomPeopleSection({ group, openAdd }: { group: Bot; openAdd: (preset?: PersonPreset) => void }) {
  const store = useStore()
  const f = useRoomFacts(group)
  const [removing, setRemoving] = useState<Person | null>(null)
  const [cancelling, setCancelling] = useState<InvitedRow | null>(null)
  const [showEarlier, setShowEarlier] = useState(false)
  const stays = f.model.stays
  const members = inTheRoom(stays, f.people.people, f.agents)
  const invited = invitedRows(f.people.invites, f.people.people, group.id, f.agents, Date.now())
  const gone = earlier(stays, f.people.people).filter((p) => !invited.some((i) => i.invite.personId === p.personId))
  const busy = f.model.busy
  const faces = useGroupFaces(store, group)
  const account = useAccount()
  // `person` null is the owner.
  const face = (person: string | null, name: string) => {
    const ref = faces.face(group.id, person)
    return { seed: ref.seed, sky: ref.sky, name, src: faces.photo(group.id, ref) }
  }

  const head = (
    <div className="details-members-head">
      <span className="people-section-title">People</span>
      {f.enabled && store.isOwner ? <button className="press details-members-add ink" onClick={() => openAdd()}>Add</button> : null}
    </div>
  )
  const mine = ownerName(account.user?.name) ?? 'You'
  const you = <PersonRow face={face(null, mine)} name={mine} role="Owner" you />
  if (!f.enabled) return <div className="room-people" id="room-people">{head}{you}</div>

  const needsRow = (r: NeedsKaiRow) => {
    const person = f.people.people.find((p) => p.personId === r.personId)!
    return (
      <div key={r.personId} className="room-needs">
        <HStack gap={7}>
          <FaceButton face={face(r.personId, r.name)} name={r.name} role={INVITED} size={20} />
          <Text size="subheadline" weight="semibold" tone="text">{sentenceName(calledName(r.name))} can't open {group.name}</Text>
        </HStack>
        <Text size="compactSecondary" tone="secondary">
          {r.kind === 'revoked' ? `${sentenceName(calledName(r.name))}'s access is revoked. No agent answers here until ${calledName(r.name)} is removed or restored.` : `${sentenceName(calledName(r.name))} has none of the agents here.`}
        </Text>
        <div className="room-row-actions">
          {r.kind === 'missing' ? (
            <>
              <button className="room-action ink press" disabled={busy} onClick={() => openAdd({ personId: r.personId, giveOnly: true })}>Give {joinNames(r.missing.map((a) => a.name))}</button>
              <button className="room-action press" disabled={busy} onClick={() => setRemoving(person)}>Remove</button>
            </>
          ) : (
            <>
              <button className="room-action ink press" disabled={busy} onClick={() => setRemoving(person)}>Remove</button>
              <button className="room-action press" disabled={f.people.busy} onClick={() => void f.people.restorePerson(r.personId)}>Restore</button>
            </>
          )}
        </div>
      </div>
    )
  }

  const invitedLine = (row: InvitedRow) =>
    row.state === 'ranOut' ? `${sentenceName(calledName(row.name))}'s invite ran out`
    : row.state === 'waiting' ? `Invited · joins when ${calledName(row.name)} accepts`
    : row.missing.length ? `Accepted · joins once ${calledName(row.name)} has ${joinNames(row.missing.map((a) => a.name))}`
    : 'Accepted · joining…'

  return (
    <div className="room-people" id="room-people">
      {head}
      {f.needs.map(needsRow)}
      {you}
      {members.map((person) => {
        const missing = missingFor(person, f.agents)
        return (
          <PersonRow key={person.personId} face={face(person.personId, person.name)} name={person.name} role={missing.length ? cantUseLine(missing) : INVITED} title={seenLine(person) ?? undefined}>
            {store.isOwner && missing.length ? <button className="room-action ink press" disabled={busy} onClick={() => openAdd({ personId: person.personId, giveOnly: true })}>{giveLabel(missing)}</button> : null}
            {store.isOwner ? <button className="press bot-member-remove on-hover" disabled={busy} onClick={() => setRemoving(person)}>Remove</button> : null}
          </PersonRow>
        )
      })}
      {invited.map((row) => (
        <PersonRow key={row.invite.inviteId} face={face(row.invite.personId, row.name)} name={row.name} role={invitedLine(row)}>
          {row.state === 'ranOut' ? (
            <button className="press bot-member-remove" onClick={() => openAdd({ personId: row.invite.personId, invite: true })}>Invite again</button>
          ) : row.state === 'accepted' && row.missing.length ? (
            <button className="press bot-member-remove" disabled={busy} onClick={() => openAdd({ personId: row.invite.personId, giveOnly: true })}>Give {joinNames(row.missing.map((a) => a.name))}</button>
          ) : row.state === 'waiting' ? (
            <button className="press bot-member-remove" onClick={() => setCancelling(row)}>Cancel</button>
          ) : null}
        </PersonRow>
      ))}
      {gone.length ? (
        <>
          <button className="member-row press" aria-expanded={showEarlier} onClick={() => setShowEarlier((v) => !v)}>
            <span className="room-person-pic"><Icon name={showEarlier ? 'chevron.down' : 'chevron.right'} size={12} color="var(--secondary)" /></span>
            <Text tone="secondary" className="member-name">Earlier · {gone.length} {gone.length === 1 ? 'person' : 'people'}</Text>
          </button>
          {showEarlier
            ? gone.map((person) => (
                <PersonRow key={person.personId} face={face(person.personId, person.name)} name={person.name} role={INVITED}>
                  <button className="press bot-member-remove" disabled={busy} onClick={() => openAdd({ personId: person.personId })}>Add back</button>
                </PersonRow>
              ))
            : null}
        </>
      ) : null}
      {members.length + f.needs.length + invited.length > 0 ? (
        <Text as="div" size="footnote" tone="secondary" className="room-people-footer">
          People see what's said from when they join. Agents answer them only when @'d. Every card comes to you.
        </Text>
      ) : null}
      {f.model.error ? <Text as="div" size="footnote" tone="danger" className="room-people-footer">{f.model.error}</Text> : null}
      <Dialog
        open={removing !== null}
        {...removeConfirm(removing?.name, group.name)}
        actions={[{ title: 'Remove', destructive: true, action: () => removing && void f.model.remove(removing.personId) }]}
        onClose={() => setRemoving(null)}
      />
      <Dialog
        open={cancelling !== null}
        {...cancelInviteConfirm(cancelling?.name, group.name)}
        actions={[{ title: 'Cancel invite', destructive: true, action: () => cancelling && void f.people.revokeInvite(cancelling.invite.inviteId) }]}
        onClose={() => setCancelling(null)}
      />
    </div>
  )
}
