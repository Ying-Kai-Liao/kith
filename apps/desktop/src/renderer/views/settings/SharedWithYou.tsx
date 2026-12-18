import { useEffect, useMemo, useRef, useState } from 'react'
import type { MyUsage } from '@shared/host-contract.gen'
import { cloudRole } from '@shared/relay'
import { Button, CardSection, ProgressBar, ValueRow } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { SkyPatch } from '../../components/kith'
import { Dialog } from '../../components/Overlay'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel, useModels } from '../../lib/observable'
import type { AppModel } from '../../store/app-model'
import type { BotStore } from '../../store/bot-store'
import { useApp } from '../../store/context'
import { canLeave, leaveAll, leaveWords, possessive, type LeaveFailure, type LeaveTarget } from '../../store/member-leave'
import { OwnAccountsModel } from '../../web/own-accounts'
import { accountLine, sharedAgentRows, yourAccountsFoot, type AccountRow, type SharedAgentRow } from '../../web/shared-with-you'
import { AgentFace } from '../people/AgentFace'
import './shared-with-you.css'

/** One person who shares agents with this account, with the computers where they do: the Mac's "Shared with you" page. */
export interface Sharer {
  owner: string
  computers: SharerComputer[]
}

export interface SharerComputer extends LeaveTarget {
  online: boolean
  agents: SharedAgentRow[]
}

/** The last Hello of each computer that said it forgets a member who left, kept while it sleeps (the iPhone keeps it in storage). */
const reportedLeave = new Map<string, boolean>()

/**
 * The computers of this account that someone else owns, grouped by who shares them. The owner's name is the one their
 * rooms carry; a computer with none is a sharer of its own, under the computer's name.
 */
export function sharersOf(app: AppModel): Sharer[] {
  const out = new Map<string, Sharer>()
  for (const c of app.cloud.computers) {
    if (cloudRole(c.role) === 'owner') continue
    const store = app.store(c.computerId)
    if (store?.hello) reportedLeave.set(c.computerId, store.hello.memberLeave === true)
    const owner = [...(store?.myRooms.values() ?? [])].map((r) => r.ownerName).find((n): n is string => !!n) ?? c.name
    const sharer = out.get(owner) ?? { owner, computers: [] }
    sharer.computers.push({
      computerId: c.computerId,
      name: c.name,
      online: !!c.online,
      membershipId: c.membershipId ?? null,
      reported: reportedLeave.get(c.computerId) === true,
      agents: sharedAgentRows(store?.granted ?? []),
    })
    out.set(owner, sharer)
  }
  return [...out.values()]
}

const agentCount = (s: Sharer) => s.computers.reduce((n, c) => n + c.agents.length, 0)

/** "Shares 2 agents · on Studio Mac". */
export const sharerLine = (s: Sharer) => `${agentCount(s) === 1 ? 'Shares 1 agent' : `Shares ${agentCount(s)} agents`} · on ${s.computers.map((c) => c.name).join(', ')}`

/** Settings › Shared with you: who shares agents with this account, and Leave. Appears only for a person connected to someone else's computer. */
export function SharedWithYouSettings() {
  const app = useApp()
  useModel(app.cloud)
  useModels([...app.stores.values()])
  const sharers = sharersOf(app)
  const [open, setOpen] = useState<string | null>(null)
  const [confirm, setConfirm] = useState(false)
  const [leaving, setLeaving] = useState(false)
  const [failure, setFailure] = useState<LeaveFailure | null>(null)
  // A second click while the calls are out is the same Leave.
  const busy = useRef(false)
  const sharer = open ? sharers.find((s) => s.owner === open) ?? null : null
  // After the last computer is left the sharer is gone from the list: the page goes back to the list.
  useEffect(() => void (open && !sharer && !leaving && setOpen(null)), [open, sharer, leaving])

  const own = useOwnAccounts(app, sharer)
  const usage = useUsage(app, sharer)

  const leave = async () => {
    if (!sharer || busy.current) return
    busy.current = true
    setLeaving(true)
    setFailure(null)
    try {
      const outcome = await leaveAll(sharer.computers, sharer.owner, {
        leave: (id, membership) => app.cloud.leaveComputer(id, membership),
        forget: (id) => app.relayMacs.disconnect(id),
        refresh: () => app.cloud.refresh(),
        isOffline: (e) => e instanceof Error && 'status' in e && e.status === 0,
      })
      if (outcome.kind === 'failed') setFailure(outcome.failure)
    } finally {
      busy.current = false
      setLeaving(false)
    }
  }

  if (!sharer) return <SharerList sharers={sharers} onOpen={(s) => { setFailure(null); setOpen(s.owner) }} />
  return (
    <>
      <SharerPage
        sharer={sharer}
        usage={usage}
        accounts={own}
        leaving={leaving}
        failure={failure}
        onBack={() => setOpen(null)}
        onLeave={() => setConfirm(true)}
        onRetry={() => void leave()}
      />
      <Dialog
        open={confirm}
        title={leaveWords.title(sharer.owner)}
        message={leaveWords.message(sharer.owner, (own?.view.rows ?? []).filter((r) => r.state === 'connected').map((r) => r.name))}
        actions={[{ title: 'Leave', destructive: true, action: () => void leave() }]}
        onClose={() => setConfirm(false)}
      />
    </>
  )
}

/** The accounts the person connected on the sharer's computer, read from the first computer that answers. */
function useOwnAccounts(app: AppModel, sharer: Sharer | null): OwnAccountsModel | null {
  const store = sharer ? firstStore(app, sharer) : null
  const model = useMemo(() => (store ? new OwnAccountsModel(ownAccountsDeps(store)) : null), [store])
  useModel(model)
  useEffect(() => void model?.refresh(), [model])
  return model
}

/** This month's use on the sharer's computer: the limit and what was used. */
function useUsage(app: AppModel, sharer: Sharer | null): MyUsage | null {
  const store = sharer ? firstStore(app, sharer) : null
  const [usage, setUsage] = useState<MyUsage | null>(null)
  useEffect(() => {
    setUsage(null)
    if (!store) return
    let live = true
    void store.ready().then((c) => c.call<MyUsage>('myUsage', {}, 30_000)).then((u) => live && setUsage(u), () => {})
    return () => void (live = false)
  }, [store])
  return usage
}

const firstStore = (app: AppModel, sharer: Sharer): BotStore | null => {
  for (const c of sharer.computers) {
    const s = app.store(c.computerId)
    if (s && s.connection.kind === 'online') return s
  }
  return null
}

function ownAccountsDeps(store: BotStore) {
  return {
    myAccounts: async () => (await store.ready()).myAccounts(),
    connect: async (connector: string) => (await store.ready()).myAccountConnect(connector),
    use: async (agent: string, connector: string, on: boolean) => (await store.ready()).myAccountUse(agent, connector, on),
    disconnect: async (connector: string) => (await store.ready()).myAccountDisconnect(connector),
    open: (url: string) => (window.kith.app.openExternal(url), true),
  }
}

/** One row per sharer: face, name, "Shares 2 agents · on Studio Mac". */
export function SharerList({ sharers, onOpen }: { sharers: Sharer[]; onOpen: (s: Sharer) => void }) {
  return (
    <CardSection title={null} footer="What people share with you. Leave any time.">
      {sharers.map((s) => (
        <button key={s.owner} className="shared-row" onClick={() => onOpen(s)}>
          <SkyPatch id={s.owner} size={40} />
          <span className="shared-row-text">
            <Text weight="semibold" truncate>{s.owner}</Text>
            <Text size="caption" tone="secondary" truncate>{sharerLine(s)}</Text>
          </span>
          <Icon name="chevron.right" size={12} color="var(--secondary)" />
        </button>
      ))}
    </CardSection>
  )
}

/** The sharer's page in place of the list: agents, who pays, your accounts, and the red Leave. */
export function SharerPage({ sharer, usage, accounts, leaving, failure, onBack, onLeave, onRetry }: {
  sharer: Sharer
  usage: MyUsage | null
  accounts: OwnAccountsModel | null
  leaving: boolean
  failure: LeaveFailure | null
  onBack: () => void
  onLeave: () => void
  onRetry: () => void
}) {
  const { owner } = sharer
  const agents = sharer.computers.flatMap((c) => c.agents)
  const rows = accounts?.view.visible ? accounts.view.rows : []
  return (
    <div className="shared-page">
      <button className="shared-back" onClick={onBack}>
        <Icon name="chevron.left" size={12} weight="semibold" />
        <span>Shared with you</span>
      </button>
      <div className="shared-head">
        <SkyPatch id={owner} size={56} />
        <span className="shared-row-text">
          <Text size="title3" weight="semibold">{owner}</Text>
          <Text size="caption" tone="secondary">{sharerLine(sharer)}</Text>
        </span>
      </div>

      <CardSection title="Agents">
        {agents.length === 0
          ? [<Text key="none" tone="secondary">Nothing shared with you yet.</Text>]
          : agents.map((a) => (
              <HStack key={a.key} gap={10}>
                <AgentFace agent={a.key} size={28} />
                <Text grow>{a.name}</Text>
                {a.level ? <Text size="caption" tone="secondary">{a.level}</Text> : null}
              </HStack>
            ))}
      </CardSection>

      <CardSection title="Paid by" footer={`${owner} pays and sets the limit. The agents use ${possessive(owner)} keys, never yours.`}>
        <PaidRow owner={owner} usage={usage} />
      </CardSection>

      {rows.length > 0 ? (
        <CardSection title="Your accounts" footer={yourAccountsFoot(owner)}>
          {rows.map((r) => <AccountLine key={r.connector} row={r} owner={owner} />)}
        </CardSection>
      ) : null}

      {failure ? (
        <div className="shared-alert" role="alert">
          <Text weight="semibold" tone="danger">{failure.title}</Text>
          <Text size="caption" tone="secondary">{failure.detail}</Text>
          {failure.canRetry ? <Button kind="secondary" disabled={leaving} onClick={onRetry}>Try again</Button> : null}
        </div>
      ) : null}
      {/* Hidden while no computer of the sharer can leave yet: the lends there would stay. */}
      {canLeave(sharer.computers) ? (
        <Button kind="secondary" className="shared-leave" disabled={leaving} onClick={onLeave}>{leaving ? leaveWords.leaving : leaveWords.row(owner)}</Button>
      ) : null}
    </div>
  )
}

function AccountLine({ row, owner }: { row: AccountRow; owner: string }) {
  return <ValueRow label={row.name} detail={accountLine(row, owner)} />
}

const money = (cents: number) => `$${(cents / 100).toFixed(2)}`

function PaidRow({ owner, usage }: { owner: string; usage: MyUsage | null }) {
  const title = `${possessive(owner)} Claude account`
  const agents = usage?.agents ?? []
  const spent = agents.reduce((n, a) => n + (a.spentCents ?? 0), 0)
  if (agents.length > 0 && agents.every((a) => typeof a.limitCents === 'number')) {
    const limit = agents.reduce((n, a) => n + (a.limitCents ?? 0), 0)
    return (
      <div className="shared-paid">
        <HStack><Text grow>{title}</Text><Text tone="secondary" tabular>{`${money(spent)} of ${money(limit)}`}</Text></HStack>
        <ProgressBar value={limit > 0 ? Math.min(spent / limit, 1) : 0} label="This month" />
        <Text size="caption" tone="secondary">This month</Text>
      </div>
    )
  }
  return <ValueRow label={title} detail={usage ? `${money(spent)} this month` : 'This month'} />
}
