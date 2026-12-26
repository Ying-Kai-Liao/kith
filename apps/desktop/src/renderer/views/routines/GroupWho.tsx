import { useState } from 'react'
import type { Bot } from '@shared/models'
import { BotAvatar } from '../../components/Avatar'
import { Button } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { ModalHeader, Sheet } from '../../components/Overlay'
import { HStack, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import { roleName, routinesOfRole, type GroupRoutinesModel, type RoomRoutine } from '../../store/group-routines-store'
import { Field } from '../bots/parts'
import './routines.css'

/** A routine's Who: a role that exists, or one made with the routine (named, then given to an agent). */
export type Who = { kind: 'role'; id: string } | { kind: 'new'; name: string; agent: string }

export const NEW_ROLE = '\u0000new'

export const whoReady = (who: Who) => (who.kind === 'role' ? !!who.id : !!who.name.trim() && !!who.agent)

/** Who on the sheet and the page: the role, and the agent that has it now (shown, not chosen: hand the role over and the routine goes along). */
export function GroupWho({ model, agents, who, onChange, routine }: {
  model: GroupRoutinesModel
  agents: Bot[]
  who: Who
  onChange: (who: Who) => void
  routine: RoomRoutine | null
}) {
  useModel(model)
  const [handing, setHanding] = useState(false)
  const name = (id: string | null | undefined) => agents.find((a) => a.id === id)?.name ?? null
  // The role of a routine nobody holds is not in the list; it stays pickable.
  const known = model.roles.map((r) => ({ id: r.id, name: r.name }))
  if (who.kind === 'role' && who.id && !known.some((r) => r.id === who.id)) known.push({ id: who.id, name: roleName(who.id, model.roles) })
  const role = who.kind === 'role' ? model.roles.find((r) => r.id === who.id) ?? null : null
  const holder = name(role?.holder)
  return (
    <Field label="Who">
      {who.kind === 'role' ? (
        <>
          <select
            className="routine-input"
            aria-label="Role"
            value={who.id}
            onChange={(e) => onChange(e.target.value === NEW_ROLE ? { kind: 'new', name: '', agent: agents[0]?.id ?? '' } : { kind: 'role', id: e.target.value })}
          >
            {who.id ? null : <option value="">Choose a role</option>}
            {known.map((r) => <option key={r.id} value={r.id}>{r.name}</option>)}
            <option value={NEW_ROLE}>New role…</option>
          </select>
          {who.id ? (
            <HStack gap={8}>
              <Text size="caption" tone={holder ? 'secondary' : 'attention'}>{holder ? `${holder} has it now` : 'Nobody now'}</Text>
              <Spacer />
              {routine || role ? <button className="press sheet-retry" onClick={() => setHanding(true)}>{holder ? 'Change' : 'Choose'}</button> : null}
            </HStack>
          ) : null}
          {who.id ? <RoleSheet model={model} agents={agents} role={who.id} open={handing} onClose={() => setHanding(false)} /> : null}
        </>
      ) : (
        <VStack gap={8}>
          <input className="routine-input" aria-label="Role name" value={who.name} placeholder="e.g. Researcher" onChange={(e) => onChange({ ...who, name: e.target.value })} />
          <select className="routine-input" aria-label="Agent" value={who.agent} onChange={(e) => onChange({ ...who, agent: e.target.value })}>
            {agents.map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}
          </select>
          <HStack gap={8}>
            <Text size="caption" tone="secondary">Name it, then choose an agent</Text>
            <Spacer />
            <button className="press sheet-retry" onClick={() => onChange({ kind: 'role', id: '' })}>Use a role</button>
          </HStack>
        </VStack>
      )}
    </Field>
  )
}

/** The role sheet: a tap on an agent hands the role over at once; Remove role leaves nobody holding it. */
export function RoleSheet({ model, agents, role, open, onClose }: {
  model: GroupRoutinesModel
  agents: Bot[]
  role: string
  open: boolean
  onClose: () => void
}) {
  useModel(model)
  const found = model.roles.find((r) => r.id === role) ?? null
  const label = roleName(role, model.roles)
  const count = routinesOfRole(model.routines, role)
  const busy = model.working.has(`role:${role}`)
  const give = async (agent: string | null) => {
    if (busy) return
    if (await model.setRole(role, agent)) onClose()
  }
  return (
    <Sheet open={open} onClose={onClose} width={420} dismissOnDim>
      <VStack className="routine-editor">
        <ModalHeader title={label} />
        <VStack gap={8} className="routine-form-body">
          <Text size="caption" tone="secondary">{count === 0 ? 'No routines' : `${count} ${count === 1 ? 'routine' : 'routines'}`} · Who has it</Text>
          {agents.map((a) => (
            <button key={a.id} className="member-row press" disabled={busy} onClick={() => void give(a.id)}>
              <BotAvatar bot={a} size={28} />
              <span className="member-name">{a.name}</span>
              <Spacer />
              {found?.holder === a.id ? <Icon name="checkmark" size={12} weight="semibold" /> : null}
            </button>
          ))}
          <Text size="caption" tone="secondary">One agent at a time. An agent can have more than one role.</Text>
          {model.error ? <Text size="caption" tone="danger">{model.error}</Text> : null}
          {found && !found.reserved ? <Button disabled={busy} onClick={() => void give(null)}>Remove role</Button> : null}
        </VStack>
      </VStack>
    </Sheet>
  )
}

/** An agent's roles in the group: a tap gives or takes each; a new role is named and given to this agent. */
export function AgentRoleSheet({ model, agent, open, onClose }: {
  model: GroupRoutinesModel
  agent: Bot
  open: boolean
  onClose: () => void
}) {
  useModel(model)
  const [naming, setNaming] = useState('')
  const toggle = async (id: string, held: boolean) => {
    if (model.working.has(`role:${id}`)) return
    await model.setRole(id, held ? null : agent.id)
  }
  const make = async () => {
    const name = naming.trim()
    if (!name) return
    if (await model.setRole(name, agent.id)) setNaming('')
  }
  return (
    <Sheet open={open} onClose={onClose} width={420} dismissOnDim>
      <VStack className="routine-editor">
        <ModalHeader title={`${agent.name}'s roles`} />
        <VStack gap={4} className="routine-form-body">
          {model.roles.length === 0 ? <Text size="caption" tone="secondary">No roles yet.</Text> : null}
          {model.roles.map((r) => {
            const mine = r.holder === agent.id
            return (
              <button key={r.id} className="member-row press" disabled={model.working.has(`role:${r.id}`)} onClick={() => void toggle(r.id, mine)}>
                <span className="member-name">{r.name}</span>
                <Spacer />
                {mine ? <Icon name="checkmark" size={12} weight="semibold" /> : r.holder ? <Text size="caption" tone="secondary">moves here</Text> : null}
              </button>
            )
          })}
          <HStack gap={8}>
            <input className="routine-input" aria-label="New role" value={naming} placeholder="New role" onChange={(e) => setNaming(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') void make() }} />
            <Button disabled={!naming.trim() || model.working.has(`role:${naming.trim().toLowerCase()}`)} onClick={() => void make()}>Add</Button>
          </HStack>
          <Text size="caption" tone="secondary">Choosing a role someone else has moves it to {agent.name}.</Text>
          {model.error ? <Text size="caption" tone="danger">{model.error}</Text> : null}
        </VStack>
      </VStack>
    </Sheet>
  )
}
