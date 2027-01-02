import { useEffect, useState, type ReactNode } from 'react'
import { Button, CardSection, IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'
import { agentsLine, cpuOf, diskOf, kithDisks, memoryOf, percent, problems, rowStatus, shownProblems, stateOf, updatedAgo, type Problem } from '../../lib/machine-health'
import { prefs, usePref } from '../../lib/prefs'
import { ROW_POLL_MS, SHEET_POLL_MS, useMachineHealth } from '../../lib/use-machine-health'
import type { BotStore } from '../../store/bot-store'
import { relativeDay } from './parts'
import { openSettingsWindow } from './profile-menu'
import './machine-now.css'

/** " · Busy" after a computer's name on its row or roster heading; nothing for ok, unknown, a failed call or a Mac that can't be reached. */
export function MachineStatus({ store }: { store: BotStore }) {
  const status = rowStatus(useMachineHealth(store, ROW_POLL_MS)?.health)
  if (!status) return null
  return <span className={status.warning ? 'machine-status warning' : 'machine-status'}> · {status.text}</span>
}

/** The roster's card for a Mac whose agents are held back or that is almost out of space: the higher problem not dismissed, one action. */
export function MachineNotice({ store }: { store: BotStore }) {
  const got = useMachineHealth(store, ROW_POLL_MS)
  const [dismissals, setDismissals] = usePref(prefs.dismissedMachineProblems)
  const id = store.computer.id
  const { shown, dismissals: kept } = shownProblems(id, problems(store.hostName, got?.health), dismissals, store.connection.kind === 'online' ? got?.health : null)
  useEffect(() => {
    if (kept !== dismissals) prefs.dismissedMachineProblems.set(kept)
  }, [kept, dismissals])
  const problem = shown[0]
  if (!problem) return null
  const dismiss = () =>
    setDismissals([...dismissals.filter((d) => !(d.computer === id && d.kind === problem.kind)), { computer: id, kind: problem.kind, freeBytes: problem.freeBytes }])
  return <ProblemCard problem={problem} action={`Open ${store.hostName}`} onDismiss={dismiss} />
}

function ProblemCard({ problem, action, onDismiss }: { problem: Problem; action?: string; onDismiss?: () => void }) {
  const className = ['settings-problem', action && 'stacked', onDismiss && 'dismissable'].filter(Boolean).join(' ')
  return (
    <div className={className} role="group" aria-label={`${problem.title}. ${problem.detail}`}>
      <Icon name="exclamationmark.triangle" size={20} color="var(--attention)" />
      <div className="settings-problem-text">
        <div className="settings-problem-title">{problem.title}</div>
        <div className="settings-problem-detail">{problem.detail}</div>
      </div>
      {action ? (
        <Button title={action} onClick={() => openSettingsWindow('computers')}>
          <span className="settings-problem-action">{action}</span>
        </Button>
      ) : null}
      {onDismiss ? <IconButton title="Dismiss" icon="xmark" size={24} className="settings-problem-dismiss" onClick={onDismiss} /> : null}
    </div>
  )
}

function Meter({ ratio, strained }: { ratio: number; strained: boolean }) {
  return (
    <div className={strained ? 'machine-meter strained' : 'machine-meter'} aria-hidden>
      <div style={{ width: `${Math.round(Math.max(0, Math.min(1, ratio)) * 100)}%` }} />
    </div>
  )
}

function Line({ label, value, meter, strained }: { label: string; value: ReactNode; meter?: number; strained?: boolean }) {
  return (
    <div className="settings-row machine-line">
      <div className="machine-line-text">
        <Text size="callout">{label}</Text>
        <Text size="callout" tone="secondary">{value}</Text>
      </div>
      {meter !== undefined ? <Meter ratio={meter} strained={!!strained} /> : null}
    </div>
  )
}

/** "Right now" in a computer's sheet: its agents, CPU, memory and Kith's disks, refreshed every few seconds while it is open. */
export function MachineNow({ store }: { store: BotStore }) {
  const got = useMachineHealth(store, SHEET_POLL_MS)
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(t)
  }, [])
  if (!store.isOwner) return null
  const c = store.connection
  if (c.kind !== 'online') {
    const seen = c.kind === 'computerOffline' && c.lastSeen ? `Last seen ${relativeDay(new Date(c.lastSeen))}` : null
    return seen ? <Text as="div" size="caption" tone="secondary" className="settings-hint">{seen}</Text> : null
  }
  if (!got) return null
  const { health: h, at } = got
  if (stateOf(h) === 'unknown') {
    return <Text as="div" size="caption" tone="secondary" className="settings-hint">Update Kith on this Mac to see how it's doing.</Text>
  }
  const cpu = cpuOf(h)
  const busy = stateOf(h) === 'busy'
  const mem = memoryOf(h)
  const agents = agentsLine(h)
  const cards = problems(store.hostName, h)
  return (
    <>
      {cards.map((p) => <ProblemCard key={p.kind} problem={p} />)}
      <CardSection title="Right now" footer={updatedAgo(at, now)}>
        {[
          agents ? <Line key="agents" label="Agents" value={agents} /> : null,
          cpu ? <Line key="cpu" label="CPU" value={percent(cpu.percent)} meter={cpu.percent / 100} strained={busy} /> : null,
          ...(busy && cpu?.load1 != null && cpu.cores
            ? [<Line key="load" label="Load" value={`${Math.round(cpu.load1)} on ${cpu.cores} cores`} />]
            : []),
          ...(busy && typeof h.claudeProcesses === 'number' ? [<Line key="claude" label="Claude processes" value={h.claudeProcesses} />] : []),
          mem ? <Line key="mem" label="Memory" value={`${mem.word} · ${mem.line}`} meter={mem.ratio} strained={mem.strained} /> : null,
          ...kithDisks(h).map((d) => {
            const disk = diskOf(h, d)
            return <Line key={d.mount} label={disk.name} value={disk.line} meter={disk.ratio} strained={disk.strained} />
          }),
        ].filter(Boolean)}
      </CardSection>
    </>
  )
}
