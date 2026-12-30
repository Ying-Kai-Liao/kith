import { useEffect, useMemo, useState } from 'react'
import { PersonFace } from '../../components/kith/PersonFace'
import { accountsPrivacyLine, accountsChoseLine, ACCOUNTS_SWITCH_SUB, accountsSwitchTitle, levelName, serviceLabel, turnOffBody, turnOffTitle } from '@shared/people-share'
import type { Person, Role } from '@shared/people'
import type { Contact } from '@shared/cloud-contract.gen'
import { calledName, listedPersonName, sentenceName } from '@shared/person-name'
import drive from '../../assets/google-drive.svg'
import { Switch } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Dialog, ModalHeader, SheetPage } from '../../components/Overlay'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import type { BotStore } from '../../store/bot-store'
import { GuestAccountsModel } from '../../store/guest-accounts'
import type { GuestRoutinesModel } from '../../store/guest-routines'
import { guestAccountsDepsFor } from '../../store/people-cloud'
import { peopleFor } from '../../store/people-store'
import { InkButton, TextButton, Tick } from './Ink'
import { PageRoutines, useGuestRoutines } from './Routines'
import './people.css'

/** The switch row: a face, "Can use <name>'s accounts", "Like Google Drive, read only", and the switch (ink). */
export function OwnAccountsSwitch({ userId, name, on, disabled, onChange }: { userId: string; name: string; on: boolean; disabled?: boolean; onChange: (on: boolean) => void }) {
  return (
    <div className="people-row people-switch-row">
      <PersonFace seed={userId} name={name} size={28} />
      <span className="people-row-text">
        <span className="people-row-name">{accountsSwitchTitle(name)}</span>
        <span className="people-row-sub">{ACCOUNTS_SWITCH_SUB}</span>
      </span>
      <Switch className="ink" on={on} disabled={disabled} label={accountsSwitchTitle(name)} onChange={onChange} />
    </div>
  )
}

/** The privacy line, shown while the switch is on. */
export function OwnAccountsFoot({ name, agent, computer }: { name: string; agent: string; computer: string }) {
  return <Text size="footnote" tone="secondary">{accountsPrivacyLine(name, agent, computer)}</Text>
}

/** The model for one computer's switches, loaded for one agent (or every agent). Null until the host has said it knows them. */
export function useGuestAccounts(store: BotStore, agent?: string): GuestAccountsModel {
  const model = useMemo(() => new GuestAccountsModel(guestAccountsDepsFor(store)), [store])
  useModel(model)
  useEffect(() => void model.load(agent), [model, agent])
  return model
}

const added = (at: number | null) => (at ? `Added ${new Date(at).toLocaleDateString('en-GB', { day: 'numeric', month: 'short', ...(new Date(at).getFullYear() === new Date().getFullYear() ? {} : { year: 'numeric' as const }) })}` : null)

/**
 * One share on its own page: what the person can do, the accounts switch with a row per service they chose (never an
 * email), and Stop sharing. It replaces the Can ask / Can work / Stop sharing menu.
 */
export function ShareAgentPage({ store, personId, agent, agentName, accounts: given, routines: givenRoutines, contacts = [], onBack }: { store: BotStore; personId: string; agent: string; agentName: string; accounts?: GuestAccountsModel; routines?: GuestRoutinesModel; contacts?: readonly Contact[]; onBack: () => void }) {
  const people = peopleFor(store)
  useModel(people)
  const own = useGuestAccounts(store, agent)
  const accounts = given ?? own
  useModel(accounts)
  const ownRoutines = useGuestRoutines(store, agent, givenRoutines)
  const routines = givenRoutines ?? ownRoutines
  useModel(routines)
  /** The body of Stop sharing's question while it is up. */
  const [stopping, setStopping] = useState<string | null>(null)
  const [asking, setAsking] = useState(false)
  const person: Person | undefined = people.people.find((p) => p.personId === personId)
  if (!person) return null
  const held: Role = person.agents[agent] ?? 'guest'
  const share = accounts.get(agent, person.personId)
  const on = share?.ownAccounts === true
  const set = (role: Role) => void people.setAccess(person.personId, { ...person.agents, [agent]: role })
  const switchTo = (next: boolean) => {
    if (!next && accounts.needsConfirmToTurnOff(agent, person.personId)) return setAsking(true)
    void accounts.set(agent, person.personId, next)
  }
  const services = share?.services ?? []
  const name = listedPersonName(person, contacts)
  const called = calledName(name)
  const stopSharing = () => { void people.removeAgent(person, agent); onBack() }
  const askToStop = async () => {
    const body = await routines.beforeStop(agent, agentName, person.personId, called)
    if (body === null) stopSharing()
    else if (body !== undefined) setStopping(body)
  }
  return (
    <SheetPage>
      <ModalHeader title={agentName} />
      <VStack gap={14} className="people-body">
        <div className="people-head">
          <PersonFace seed={person.userId ?? person.personId} sky={person.sky} name={name} size={64} />
          <Text weight="semibold">{name}</Text>
          <Text size="footnote" tone="secondary">{[agentName, added(person.createdAt)].filter(Boolean).join(' · ')}</Text>
        </div>
        <VStack gap={2}>
          <Text size="caption" tone="secondary">Can do</Text>
          {(['guest', 'member'] as const).map((role) => (
            <button key={role} className="people-row" role="radio" aria-checked={held === role || (role === 'guest' && held !== 'member')} onClick={() => set(role)}>
              <span className="people-row-text"><span className="people-row-name">{levelName(role === 'member' ? 'work' : 'ask')}</span></span>
              <Tick on={role === 'member' ? held === 'member' : held !== 'member'} />
            </button>
          ))}
          <PageRoutines model={routines} agent={agent} person={person.personId} name={called} computer={store.hostName} />
        </VStack>
        {accounts.supported && person.userId ? (
          <VStack gap={2}>
            <Text size="caption" tone="secondary">{`${sentenceName(called)}'s accounts`}</Text>
            <OwnAccountsSwitch userId={person.userId} name={called} on={on} disabled={accounts.busy} onChange={switchTo} />
            {on ? services.map((s) => (
              <div key={s} className="people-row">
                {s === 'composio-googledrive' ? <img src={drive} alt="" width={28} height={28} style={{ borderRadius: 7 }} /> : <Icon name="link" size={20} color="var(--secondary)" />}
                <span className="people-row-text">
                  <span className="people-row-name">{serviceLabel(s)}</span>
                  <span className="people-row-sub">{accountsChoseLine(called, agentName)}</span>
                </span>
              </div>
            )) : null}
            {on ? <OwnAccountsFoot name={called} agent={agentName} computer={store.hostName} /> : null}
            {accounts.error ? <Text size="footnote" tone="danger">{accounts.error}</Text> : null}
          </VStack>
        ) : null}
        <InkButton onClick={onBack}>Done</InkButton>
        <TextButton destructive disabled={routines.checkingStop(agent, person.personId)} onClick={() => void askToStop()}>{`Stop sharing ${agentName}`}</TextButton>
      </VStack>
      <Dialog
        open={asking}
        title={turnOffTitle(agentName, called)}
        message={turnOffBody(agentName, called, services.map(serviceLabel).join(', ') || 'accounts')}
        actions={[{ title: 'Turn off', destructive: true, action: () => void accounts.set(agent, person.personId, false) }]}
        onClose={() => setAsking(false)}
      />
      <Dialog
        open={stopping !== null}
        title={`Stop sharing ${agentName} with ${called}?`}
        message={stopping}
        actions={[{ title: 'Stop sharing', destructive: true, action: stopSharing }]}
        onClose={() => setStopping(null)}
      />
    </SheetPage>
  )
}
