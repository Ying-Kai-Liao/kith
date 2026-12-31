import { useState } from 'react'
import { isGroup, isWorking, type Bot } from '@shared/models'
import { ROOM_NO_PROJECT, roomChipOf } from '@shared/place-folders'
import { AgentIcon } from '../../components/AgentIcon'
import { BotAvatar, GroupAvatar } from '../../components/Avatar'
import { IconButton, TabChoice } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import type { KithInfoStore } from '../../store/kith-info-store'
import { BotSettingsPanel } from '../bots/BotEditorView'
import { AccessTab } from '../bots/kith/AccessTab'
import { KithDetails, KithHeader } from '../bots/kith/KithDetails'
import { useKithInfo } from '../bots/kith/use-kith'
import { MemoryCard } from '../bots/MemoryView'
import { isFlagged, NativeBotNotice } from '../bots/NativeBotNotice'
import { FollowUpsSection } from '../routines/FollowUpsSection'
import { RoutinesView } from '../routines/RoutinesView'
import { GroupRoutinesSection, useGroupRoutines } from '../routines/GroupRoutinesSection'
import { AgentRoleSheet, RoleSheet } from '../routines/GroupWho'
import { roleLine, unheldRoles } from '../../store/group-routines-store'
import { canHaveRoutines } from '@shared/quick-chat'
import { MacChatButton } from './MacChatButton'
import { RoomProjectSheet } from '../bots/PlaceFolderPicker'
import { BotGuestAvatar } from '../../components/kith'
import { botGuestsFor } from '../../store/bot-guests-store'
import { useModel } from '../../lib/observable'
import { botRowLine } from '@shared/room-join'
import { groupCount } from '@shared/group-count'
import { roomBotsOf } from './room-bots'
import { RoomPeopleSection, type PersonPreset } from './RoomPeople'
import { MemberRoomInfo } from './MemberRoom'
import { OwnerRoomNotifications } from './RoomNotifications'
import { BotTag } from './Tags'
import { PeopleGroupAvatar } from './people/PeopleGroupAvatar'
import { useGroupPeople } from './people/people-chat'
import './conversation.css'
import '../bots/bots.css'
import './details-panel.css'
import './agent-sheet.css'

export type DetailsTab = 'details' | 'memory' | 'access' | 'settings'

const TABS: { id: DetailsTab; label: string }[] = [
  { id: 'details', label: 'Details' },
  { id: 'memory', label: 'Memory' },
  { id: 'access', label: 'Access' },
  { id: 'settings', label: 'Settings' },
]

/** The inspector beside a conversation (Grok Bot's): who the bot is, then its details, memory and settings. */
export function DetailsPanel({ botId, routineId, callBlocked, onCall, tab, setTab, editGroup, addMember, addPerson, close }: {
  botId: string
  routineId: string | null
  /** Why a call can't start now (offline, no voice); null when it can. */
  callBlocked: string | null
  /** Starts a call in this chat; null while one is running. */
  onCall: (() => void) | null
  tab: DetailsTab
  setTab: (tab: DetailsTab) => void
  editGroup: () => void
  /** Opens the Add sheet (agents and bots) for this group. */
  addMember: () => void
  /** Opens the Add person sheet for this room (SPEC §2). */
  addPerson: (preset?: PersonPreset) => void
  close: () => void
}) {
  const store = useStore()
  const bot = store.bots.get(botId) ?? null
  const group = !!bot && isGroup(bot)
  const kith = useKithInfo(botId, true)
  // Access is the owner's page on a Kith agent whose host knows kith details; every other bot keeps its tabs.
  const hasAccess = !!bot?.hqAgent && store.isOwner && !!kith && !kith.unsupported
  const tabs = hasAccess ? TABS : TABS.filter((t) => t.id !== 'access')
  const shownTab = tabs.some((t) => t.id === tab) ? tab : 'details'
  return (
    <div className="details-panel">
      <div className="details-drag" />
      <div className="details-actions">
        <MacChatButton className="ringed" title="Close details" icon="xmark" onClick={close} />
      </div>
      <div className="details-scroll">
        {bot ? <Identity bot={bot} kith={kith} /> : null}
        {bot && !isFlagged(bot) ? (
          <div className="details-call">
            <button className="call-capsule" disabled={!onCall || !!callBlocked} title={callBlocked ?? (onCall ? 'Start a voice call' : 'A call is running')} onClick={() => onCall?.()}>
              <Icon name="phone.fill" size={12} weight="medium" /> {onCall ? 'Call' : 'In call'}
            </button>
          </div>
        ) : null}
        {bot && group && store.myRooms.has(bot.id) ? (
          <MemberRoomInfo room={bot} />
        ) : bot && group ? (
          <GroupMembersList group={bot} editGroup={editGroup} addMember={addMember} addPerson={addPerson} />
        ) : bot && isFlagged(bot) ? (
          <NativeBotNotice bot={bot} />
        ) : (
          <>
            <TabChoice label="Conversation details" selection={shownTab} options={tabs} onChange={setTab} />
            <div key={shownTab} className="details-tab fade-in">
              {shownTab === 'details' ? (
                <DetailsBody botId={botId} routineId={routineId} kith={kith} />
              ) : shownTab === 'memory' ? (
                <MemoryCard botId={botId} />
              ) : shownTab === 'access' && kith && bot?.hqAgent ? (
                <AccessTab agent={bot.hqAgent} kith={kith} />
              ) : (
                <BotSettingsPanel botId={botId} part="rarely" />
              )}
            </div>
          </>
        )}
      </div>
    </div>
  )
}

/** Details: about, cost, schedules and routines, projects, harness, skills. An hq bot's Kith details lead; without them the form's About card and the routines stand alone. */
function DetailsBody({ botId, routineId, kith }: { botId: string; routineId: string | null; kith: KithInfoStore | null }) {
  // One list of routines: the Kith schedules rows KithDetails offers as `extra` would repeat them.
  const store = useStore()
  const offered = canHaveRoutines(store.bots.get(botId))
  const routines = () => <><FollowUpsSection botId={botId} /><RoutinesView botId={botId} initialId={routineId} /></>
  if (kith && !kith.unsupported && kith.info) {
    // No `routines` for a built-in bot: KithDetails then draws neither the card nor the schedules (or their error).
    return <KithDetails kith={kith} about={<BotSettingsPanel botId={botId} part="often" bare />} routines={offered ? routines : undefined} />
  }
  return (
    <>
      {kith ? <KithDetails kith={kith} /> : null}
      <BotSettingsPanel botId={botId} part="often" />
      {offered ? routines() : null}
    </>
  )
}

/** The bot's avatar and name, and what runs it (a group: how many bots it has). */
function Identity({ bot, kith }: { bot: Bot; kith: KithInfoStore | null }) {
  const store = useStore()
  const group = isGroup(bot)
  const { people, others } = useGroupPeople(bot)
  const room = store.myRooms.get(bot.id)
  return (
    <div className="details-identity">
      {group ? <PeopleGroupAvatar bot={bot} size={72} fallback={<GroupAvatar members={store.members(bot)} size={64} />} /> : <BotAvatar bot={bot} size={64} />}
      <span className="details-name">{bot.name}</span>
      <span className="details-subtitle">
        {group ? (
          groupCount(others.length ? people.length : room ? 0 : 1, room?.agents.length ?? bot.members.length)
        ) : (
          <>
            <AgentIcon registry={store.hello?.backends.find((b) => b.id === bot.backend)?.registry ?? bot.backend} size={12} />
            {store.backendName(bot.backend)}
            {bot.model ? ` · ${bot.model}` : null}
            {kith && bot.hqAgent ? <KithHeader agent={bot.hqAgent} kith={kith} /> : null}
          </>
        )}
      </span>
    </div>
  )
}

/** A group's agents and outside bots (Grok Bot's member list); clicking an agent opens its own chat. */
/** The room's project, owner only, above the people: the same sheet as the header chip. */
function RoomProjectRow({ groupId }: { groupId: string }) {
  const store = useStore()
  // With people in the group, its headings are all set the same way.
  const peopled = useGroupPeople(store.bots.get(groupId)).others.length > 0
  const [picking, setPicking] = useState(false)
  const folder = store.roomFolder(groupId)
  if (!folder) return null
  const chip = roomChipOf(folder)
  return (
    <div className="room-project">
      <div className="details-members-head">
        {peopled ? <span className="people-section-title">Project</span> : <Text size="caption" weight="semibold" tone="secondary">PROJECT</Text>}
      </div>
      <button className="member-row press room-project-row" onClick={() => setPicking(true)} aria-label={chip.aria}>
        <span className="room-person-pic"><Icon name={folder.missing ? 'exclamationmark.triangle' : 'arrow.triangle.branch'} size={18} color={folder.missing ? 'var(--attention)' : 'var(--secondary)'} /></span>
        <VStack as="span" gap={1} grow>
          <span className="member-name">Project</span>
          <Text size="compactSecondary" tone={folder.missing ? 'attention' : 'secondary'} truncate>{folder.inherited ? ROOM_NO_PROJECT : (folder.project ?? folder.name)}</Text>
        </VStack>
        <Icon name="chevron.right" size={10} weight="semibold" color="var(--tertiary)" />
      </button>
      <RoomProjectSheet groupId={groupId} open={picking} onClose={() => setPicking(false)} />
    </div>
  )
}

function GroupMembersList({ group, editGroup, addMember, addPerson }: { group: Bot; editGroup: () => void; addMember: () => void; addPerson: (preset?: PersonPreset) => void }) {
  const store = useStore()
  // The owner's bot list names the outside bots and says where each runs.
  const guests = useModel(botGuestsFor(store))
  const outside = roomBotsOf(store, group)
  const { others } = useGroupPeople(group)
  const total = group.members.length
  // The owner's roles and routines (null for anyone else): the line under an agent, the empty roles, and the Routines after Agents.
  const roles = useGroupRoutines(group.id)
  const [rolesOf, setRolesOf] = useState<Bot | null>(null)
  const [choosing, setChoosing] = useState<string | null>(null)
  const agents = store.members(group).filter((b) => b.hqAgent)
  return (
    <div className="details-members">
      <RoomProjectRow groupId={group.id} />
      {store.isOwner ? <RoomPeopleSection group={group} openAdd={addPerson} /> : null}
      <div className="details-members-head">
        {others.length ? <span className="people-section-title">Agents</span> : <Text size="caption" weight="semibold" tone="secondary">AGENTS AND BOTS</Text>}
        {store.isOwner ? <button className="press details-members-add ink" onClick={addMember}>Add</button> : null}
      </div>
      {store.members(group).map((bot) => (
        <div key={bot.id} className="member-row removable">
          <button className="member-open press" title={`Open ${bot.name}'s own chat`} onClick={() => store.setSelection(bot.id)}>
            <BotAvatar bot={bot} size={32} />
            <VStack as="span" gap={1} grow>
              <span className={others.length ? 'member-name person-row-name agent' : 'member-name'}>{bot.name}</span>
              {roles && roleLine(roles.roles, bot.id) ? <Text size="compactSecondary" tone="secondary" className="member-name">{roleLine(roles.roles, bot.id)}</Text> : null}
              {isWorking(bot) ? <Text size="compactSecondary" tone="secondary" className="member-name">{bot.activity || 'Working…'}</Text>
                : others.length && !(roles && roleLine(roles.roles, bot.id)) ? <Text size="compactSecondary" tone="secondary">{`Answers when you write @${bot.name}`}</Text> : null}
            </VStack>
          </button>
          {roles && bot.hqAgent ? <button className="press details-members-add" title={`Roles of ${bot.name}`} onClick={() => setRolesOf(bot)}>Role</button> : null}
          {total > 1 ? <IconButton title={`Remove ${bot.name} from the group`} icon="xmark" onClick={() => store.removeMember(group, bot.id)} /> : null}
        </div>
      ))}
      {roles ? unheldRoles(roles.routines, roles.roles).map((r) => (
        <div key={r.id} className="member-row">
          <span className="member-open">
            <VStack as="span" gap={1} grow>
              <span className="member-name">{r.name}</span>
              <Text size="compactSecondary" tone="attention">Nobody now</Text>
            </VStack>
          </span>
          <button className="press details-members-add" onClick={() => setChoosing(r.id)}>Choose</button>
        </div>
      )) : null}
      {outside.map((bot) => (
        <div key={bot.id} className="member-row removable bot-member">
          <div className="member-open">
            <BotGuestAvatar provider={bot.provider} size={32} />
            <VStack as="span" gap={1} grow>
              <span className="member-name"><span className="bot-name">{bot.name}</span><BotTag /></span>
              <Text size="compactSecondary" tone="secondary">{botRowLine(guests.bots.find((g) => g.botId === bot.id) ?? { provider: bot.provider, ownerName: null, ownerPerson: null })}</Text>
            </VStack>
          </div>
          {store.isOwner ? <button className="press bot-member-remove" onClick={() => store.removeMember(group, bot.id)}>Remove</button> : <span />}
        </div>
      ))}
      {roles ? <GroupRoutinesSection group={group} model={roles} /> : null}
      {roles && rolesOf ? <AgentRoleSheet model={roles} agent={rolesOf} open onClose={() => setRolesOf(null)} /> : null}
      {roles && choosing ? <RoleSheet model={roles} agents={agents} role={choosing} open onClose={() => setChoosing(null)} /> : null}
      {store.isOwner && others.length ? <OwnerRoomNotifications group={group} /> : null}
      <button className="member-row press" onClick={editGroup}>
        <span className="member-add-icon">
          <Icon name="square.and.pencil" size={14} color="var(--secondary)" />
        </span>
        <Text tone="secondary" className="member-name">Edit group</Text>
      </button>
    </div>
  )
}
