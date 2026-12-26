import { useEffect, useMemo } from 'react'
import type { Person } from '@shared/people'
import { Switch } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import type { BotStore } from '../../store/bot-store'
import { GuestRoutinesModel, stoppedLine } from '../../store/guest-routines'
import { guestRoutinesDepsFor } from '../../store/people-cloud'
import type { ShareModel } from '../../store/share-agents'
import './people.css'

/** The model for one computer's routines switches, read on each open. A given model (the gallery) is left alone. */
export function useGuestRoutines(store: BotStore, agent: string, given?: GuestRoutinesModel): GuestRoutinesModel {
  const model = useMemo(() => new GuestRoutinesModel(guestRoutinesDepsFor(store)), [store])
  useModel(model)
  useEffect(() => void (given ? undefined : model.load(agent)), [model, agent, given])
  return model
}

function RoutinesSwitch({ name, icon, on, disabled, onChange }: { name: string; icon?: boolean; on: boolean; disabled?: boolean; onChange: (on: boolean) => void }) {
  const label = `Routines for ${name}`
  return (
    <div className="people-row people-switch-row">
      {icon ? <span className="people-row-icon"><Icon name="clock" size={18} /></span> : null}
      <span className="people-row-text">
        <span className="people-row-name">{label}</span>
        <span className="people-row-sub wrap">Checks and reminders count toward your usage</span>
      </span>
      <Switch className="ink" on={on} disabled={disabled} label={label} onChange={onChange} />
    </div>
  )
}

/** The row of a share that exists: the host's value, changed at once, with what there is to say about it underneath. */
function LiveRoutines({ model, agent, person, name, computer, icon, onTook }: { model: GuestRoutinesModel; agent: string; person: string; name: string; computer: string; icon?: boolean; onTook?: () => void }) {
  const share = model.get(agent, person)
  if (!share) return null
  const stopped = stoppedLine(name, share)
  const failure = model.failure(agent, person)
  const change = (on: boolean) => void model.set(agent, person, on, { name, computer }).then((took) => { if (took && on) onTook?.() })
  return (
    <VStack gap={2}>
      <RoutinesSwitch name={name} icon={icon} on={share.on} disabled={model.changing(agent, person)} onChange={change} />
      {stopped ? <Text size="footnote" tone="secondary">{stopped}</Text> : null}
      {failure ? <Text size="footnote" tone="danger" role="status">{failure}</Text> : null}
    </VStack>
  )
}

/** On the page of one share: no icon, so the text lines up with Can ask and Can work. */
export function PageRoutines(props: { model: GuestRoutinesModel; agent: string; person: string; name: string; computer: string }) {
  return <LiveRoutines {...props} />
}

/**
 * In the share sheet. Someone who has the agent gets the live row. Before a first share the switch is only a pick, kept
 * on the share and set once it has gone through.
 */
export function ShareRoutines({ share, model, person, agent, name, computer }: { share: ShareModel; model: GuestRoutinesModel; person: Person | null | undefined; agent: string; name: string; computer: string }) {
  useModel(model)
  const sharedWith = share.phase.kind === 'shared' ? share.phase.result.personId : null
  // Again for each person picked, and after a share: the host sends no event.
  useEffect(() => void model.load(agent), [model, agent, share.userId, sharedWith])
  const id = sharedWith ?? person?.personId
  if (id && model.get(agent, id)) return <LiveRoutines model={model} agent={agent} person={id} name={name} computer={computer} icon onTook={() => share.routinesTook()} />
  // No answer yet, an old host, or someone who has the agent and no value for them: no row, never an off one.
  const has = !!person && !person.revoked && agent in person.agents
  if (model.supported !== true || person === undefined || has) return null
  return <RoutinesSwitch name={name} icon on={share.routines} disabled={share.busy || sharedWith !== null} onChange={(on) => share.setRoutines(on)} />
}
