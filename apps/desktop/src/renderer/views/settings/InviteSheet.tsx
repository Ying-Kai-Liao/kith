import { useEffect, useMemo, useState } from 'react'
import QRCode from 'qrcode'
import { followAgents, inviteJoinsLine, roomInviteStart, roomNeeds, roomParts, joinNames, type InviteRoomOption, type RoomAgent } from '@shared/room-people'
import { isGroup } from '@shared/models'
import type { CreatedInvite, Role } from '@shared/people'
import { Button, SegmentedChoice, Switch } from '../../components/Controls'
import { ModalHeader, SheetPage } from '../../components/Overlay'
import { HStack, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import type { BotStore } from '../../store/bot-store'
import { peopleFor } from '../../store/people-store'
import { roomPeopleFor } from '../../store/room-people-store'
import { ownerAgents } from './BotGuestsView'

/** "Works once, for 7 days." from the invite's own expiry, so the words stay true while the host's limit is what it is. */
export function inviteLife(expiresAt: number, now: number): string {
  const hours = Math.max(1, Math.round((expiresAt - now) / 3_600_000))
  return hours >= 48 ? `Works once, for ${Math.round(hours / 24)} days.` : `Works once, for ${hours} ${hours === 1 ? 'hour' : 'hours'}.`
}

/** Tick agents and pick Can ask or Can work for each (Can ask by default). */
export function AgentRoles({ agents, value, onChange }: { agents: { id: string; name: string }[]; value: Record<string, Role>; onChange: (v: Record<string, Role>) => void }) {
  if (agents.length === 0) return <Text size="callout" tone="secondary">No agents on this computer yet.</Text>
  return (
    <VStack gap={8}>
      {agents.map((agent) => {
        const role = value[agent.id]
        return (
          <HStack key={agent.id} gap={10} align="center">
            <Switch
              on={role !== undefined}
              label={`Give ${agent.name}`}
              onChange={(on) => {
                const next = { ...value }
                if (on) next[agent.id] = 'guest'
                else delete next[agent.id]
                onChange(next)
              }}
            >
              {agent.name}
            </Switch>
            <Spacer />
            {role ? (
              <div style={{ width: 190, flex: 'none' }}>
                <SegmentedChoice<Role> selection={role} options={[{ id: 'guest', label: 'Can ask' }, { id: 'member', label: 'Can work' }]} onChange={(r) => onChange({ ...value, [agent.id]: r })} />
              </div>
            ) : null}
          </HStack>
        )
      })}
      <Text size="footnote" tone="secondary">Can ask: answers, and changes nothing. Can work: does the work asked for, within the limits you set for the agent.</Text>
    </VStack>
  )
}

/** The group rooms that take people (only Kith agents in them, at least one), for the invite sheet's Rooms group. */
export function inviteRoomOptions(store: BotStore): InviteRoomOption[] {
  return store.roster.filter(isGroup).flatMap((group) => {
    const parts = roomParts(group.members, (id) => store.bots.get(id), () => 'Bot')
    return parts.outside.length || !parts.agents.length ? [] : [{ id: group.id, name: group.name, agents: parts.agents }]
  })
}

/** `room`: opened from a room's Add (SPEC §3): its agents on as guest and the room ticked. */
export function InviteSheet({ store, personId, room }: { store: BotStore; personId?: string; room?: { id: string; name: string; agents: RoomAgent[] } }) {
  const people = peopleFor(store)
  useModel(people)
  const agents = useMemo(() => ownerAgents(store), [store])
  const allRooms = useMemo(() => inviteRoomOptions(store), [store])
  // The Rooms group is hidden while the host's `rooms.people` setting is off.
  const gate = allRooms[0] ? roomPeopleFor(store, allRooms[0].id) : null
  useModel(gate)
  useEffect(() => void gate?.load(), [gate])
  const rooms = gate?.enabled ? allRooms : []
  const existing = people.people
  const [pick, setPick] = useState<string>(personId ?? '')
  const [name, setName] = useState('')
  const chosen = existing.find((p) => p.personId === pick)
  // Until the first edit, follow a preselected person whose access may still be loading.
  const [draft, setDraft] = useState<ReturnType<typeof roomInviteStart> | null>(null)
  const { roles, rooms: ticked } = draft ?? roomInviteStart(room, chosen?.agents)
  const [made, setMade] = useState<CreatedInvite | null>(null)
  const choose = (id: string) => {
    setPick(id)
    setDraft(null)
  }
  const ready = (pick ? !!chosen : !!name.trim()) && Object.keys(roles).length > 0 && (!room || !!gate?.enabled)
  // Rooms never switch agents on; switching a needed agent off turns its room off.
  const changeRoles = (next: Record<string, Role>) => {
    setDraft({ roles: next, rooms: followAgents(ticked, rooms, next) })
  }

  const create = async () => {
    if (!ready || people.busy) return
    const result = await people.create(pick ? { personId: pick } : { name: name.trim() }, roles, followAgents(ticked, rooms, roles))
    if (result) setMade(result)
  }

  return (
    <SheetPage>
      <ModalHeader title={made ? 'Invite ready' : 'Invite someone'} />
      {made ? (
        <InviteLinkCard invite={made} joins={inviteJoinsLine(chosen?.name ?? (name.trim() || 'The invited person'), followAgents(ticked, rooms, roles).map((id) => rooms.find((r) => r.id === id)?.name ?? id))} />
      ) : (
        <VStack gap={14} className="settings-invite-body">
          {existing.length > 0 ? (
            <VStack gap={6}>
              <Text size="caption" tone="secondary">Who</Text>
              <select className="settings-select" value={pick} disabled={people.busy} onChange={(e) => choose(e.target.value)} aria-label="Person">
                <option value="">Someone new</option>
                {existing.map((p) => <option key={p.personId} value={p.personId}>{p.name}</option>)}
              </select>
            </VStack>
          ) : null}
          {pick === '' ? (
            <input className="settings-input" placeholder="Their name" value={name} onChange={(e) => setName(e.target.value)} aria-label="Name" autoFocus />
          ) : null}
          <VStack gap={6}>
            <Text size="caption" tone="secondary">Can use</Text>
            <AgentRoles agents={agents} value={roles} onChange={changeRoles} />
          </VStack>
          {rooms.length ? (
            <VStack gap={6}>
              <Text size="caption" tone="secondary">ROOMS</Text>
              {rooms.map((r) => {
                const needs = roomNeeds(r, roles)
                return (
                  <Switch key={r.id} on={ticked.includes(r.id) && needs.length === 0} disabled={needs.length > 0} onChange={(on) => setDraft({ roles, rooms: on ? [...ticked, r.id] : ticked.filter((x) => x !== r.id) })}>
                    {r.name}{needs.length ? ` · Needs ${joinNames(needs.map((a) => a.name))}` : ''}
                  </Switch>
                )
              })}
            </VStack>
          ) : null}
          {!ready && !people.busy && agents.length > 0 ? (
            <Text size="footnote" tone="secondary">{room && !gate?.enabled ? 'Room invitations are unavailable right now.' : pick && !chosen ? 'Choose a person for this invite.' : !pick && !name.trim() ? 'Enter a name for this invite.' : 'Choose at least one agent to share.'}</Text>
          ) : null}
          {people.error ? <Text size="footnote" tone="danger">{people.error}</Text> : null}
          <HStack>
            <Spacer />
            <Button onClick={() => void create()} disabled={!ready || people.busy}>{people.busy ? 'Creating…' : 'Create invite'}</Button>
          </HStack>
        </VStack>
      )}
    </SheetPage>
  )
}

/** The link, Copy and a QR code. The link is a secret for one person: it stays on screen only. */
export function InviteLinkCard({ invite, joins, onCopied }: { invite: CreatedInvite; joins?: string | null; onCopied?: () => void }) {
  const [qr, setQr] = useState<string | null>(null)
  const [copied, setCopied] = useState(false)
  useEffect(() => {
    let live = true
    void QRCode.toDataURL(invite.link, { errorCorrectionLevel: 'M', margin: 0, width: 400, color: { dark: '#000000', light: '#ffffff' } }).then((url) => live && setQr(url), () => {})
    return () => { live = false }
  }, [invite.link])
  return (
    <VStack gap={12} align="center" className="settings-invite-body">
      {qr ? <img src={qr} alt="Invite QR code" width={180} height={180} className="settings-invite-qr" /> : null}
      <HStack gap={8} className="settings-invite-link">
        <span className="settings-code selectable" aria-label="Invite link">{invite.link}</span>
        <Button kind="secondary" onClick={() => { window.kith.app.copy(invite.link); setCopied(true); onCopied?.() }}>{copied ? 'Copied' : 'Copy'}</Button>
      </HStack>
      <Text size="callout" tone="secondary" className="settings-centered">
        {inviteLife(invite.expiresAt, Date.now())} Send this link privately. They can sign in with Google, Apple or GitHub.
      </Text>
      {joins ? <Text size="callout" tone="text" className="settings-centered">{joins}</Text> : null}
    </VStack>
  )
}
