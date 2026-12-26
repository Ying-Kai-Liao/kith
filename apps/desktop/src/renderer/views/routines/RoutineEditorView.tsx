import { useEffect, useRef, useState } from 'react'
import { Button, ChoicePicker, IconButton, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Dialog, ModalHeader } from '../../components/Overlay'
import { HStack, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { isUnsupportedHost } from '@shared/kith-info'
import { emptyDraft, errorText, sameDraft, type RoutineScheduleDraft, type RoutineSchedulePreview } from './routine'
import { canHaveRoutines } from '@shared/quick-chat'
import { draftTriggers, newRoutineId, routineTitle, runResult, whenWords, type KithRoutine, type KithRoutineRun } from './kith-routines'
import { Field } from '../bots/parts'
import { GroupWho, whoReady, type Who } from './GroupWho'
import type { GroupRoutineTarget } from './group-routine'
import { runLine } from '../../store/group-routines-store'
import './routines.css'

const UPDATE_KITH = 'Update Kith on your Mac to edit routines.'

export function RoutineEditorView({ botId, routine, saved, group }: {
  /** The agent a new routine starts on (it can pick another); an edited routine keeps its own. */
  botId: string
  routine: KithRoutine | null
  /** Called after a save or a remove. */
  saved: () => void
  /** A group's routine: the same sheet and page with a Who (a role) on top of the agent's. The routine is the group's, read through `routineAsKith`. */
  group?: GroupRoutineTarget
}) {
  const store = useStore()
  const [agentBot, setAgentBot] = useState(routine?.botId || botId)
  const [name, setName] = useState(routine ? routineTitle(routine) : '')
  const [instruction, setInstruction] = useState(routine?.task ?? '')
  const [schedule, setSchedule] = useState<RoutineScheduleDraft>(emptyDraft)
  const [timeout, setTimeoutText] = useState(routine?.timeout ? String(routine.timeout) : '')
  const [runs, setRuns] = useState<KithRoutineRun[] | null>(null)
  const [busy, setBusy] = useState(false)
  const saving = useRef(false)
  const agents = [...store.bots.values()].filter((b) => b.hqAgent && canHaveRoutines(b))
  const [error, setError] = useState<string | null>(null)
  const [advanced, setAdvanced] = useState(false)
  const [loaded, setLoaded] = useState(false)
  const [preview, setPreview] = useState<RoutineSchedulePreview | null>(null)
  const [previewError, setPreviewError] = useState<string | null>(null)
  const [checkedSchedule, setCheckedSchedule] = useState<RoutineScheduleDraft | null>(null)
  const [confirmDelete, setConfirmDelete] = useState(false)
  const [started, setStarted] = useState(false)
  const [who, setWho] = useState<Who>(() => ({ kind: 'role', id: group?.routine?.role ?? group?.role ?? group?.model.roles[0]?.id ?? '' }))
  const latest = useRef(schedule)
  latest.current = schedule

  // A one-off time or an interval stays as it is until replaced by a schedule.
  const keepsOriginal = !!routine && !routine.cron && routine.trigger?.type !== 'cron' && draftTriggers(routine, '').length > 0
  const options = [
    ...(keepsOriginal ? [{ id: 'keep', label: 'Current' }] : []),
    { id: 'cron', label: 'Schedule' },
  ]
  const limit = timeout.trim() === '' ? null : Number(timeout)
  const limitOk = limit === null || (Number.isInteger(limit) && limit >= 60 && limit <= 86_400)
  const canSave = !!name.trim() && !!instruction.trim() && (group ? whoReady(who) : !!agentBot) && limitOk && !store.isOffline && !busy && loaded && sameDraft(checkedSchedule, schedule) && previewError === null

  const loadSchedule = async () => {
    try {
      const client = await store.ready()
      const result = await client.call<RoutineSchedulePreview>('routineSchedule', {
        triggers: routine ? draftTriggers(routine, Intl.DateTimeFormat().resolvedOptions().timeZone) : [],
        timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone,
      })
      const draft = { ...result.draft, calendarStyle: 'custom' }
      if (draft.kind !== 'cron') draft.kind = 'keep'
      setSchedule(draft)
      setPreview(result)
      setCheckedSchedule(result.draft)
      setLoaded(true)
      setError(null)
    } catch (e) {
      setError(errorText(e))
    }
  }

  const checkSchedule = async () => {
    const requested = latest.current
    setPreview(null)
    setPreviewError(null)
    setCheckedSchedule(null)
    try {
      const result = await (await store.ready()).call<RoutineSchedulePreview>('routineSchedule', { draft: requested })
      if (latest.current !== requested) return
      setPreview(result)
      setCheckedSchedule(requested)
    } catch (e) {
      if (latest.current !== requested) return
      setPreviewError(errorText(e))
    }
  }

  useEffect(() => {
    void loadSchedule()
  }, [])

  // The host checks each edit to the schedule, after a short pause in typing.
  useEffect(() => {
    if (!loaded) return
    const timer = setTimeout(() => void checkSchedule(), 300)
    return () => clearTimeout(timer)
  }, [schedule])

  const save = async () => {
    if (!canSave || saving.current) return
    saving.current = true
    ;(document.activeElement as HTMLElement | null)?.blur()
    setBusy(true)
    setError(null)
    try {
      if (group) {
        // A new role is made first (its holder is the agent chosen), then the routine names it.
        const role = who.kind === 'new' ? who.name.trim() : who.id
        if (who.kind === 'new' && !(await group.model.setRole(role, who.agent))) {
          setError(group.model.error ?? 'The role could not be made.')
          return
        }
        const made = await group.model.save({
          ...(group.routine ? { id: group.routine.id } : {}),
          role: role.toLowerCase(),
          name: name.trim(),
          task: instruction.trim(),
          schedule: { draft: schedule },
        })
        if (made) saved()
        else setError(group.model.error ?? 'The routine could not be saved.')
        return
      }
      const client = await store.ready()
      const result = await client.kithScheduleSave({
        botId: agentBot,
        id: routine?.id ?? newRoutineId(name),
        task: instruction.trim(),
        draft: schedule,
        name: name.trim(),
        ...(limit !== null ? { timeout: limit } : {}),
      })
      // A refusal (an imported routine the core won't edit) says why, and the editor stays open.
      if (result.error) setError(result.error)
      else saved()
    } catch (e) {
      setError(isUnsupportedHost(e) ? UPDATE_KITH : errorText(e))
    } finally {
      saving.current = false
      setBusy(false)
    }
  }

  useEffect(() => {
    if (!routine) return
    let live = true
    if (group) {
      void group.model.runs(routine.id, 5).then((r) => {
        if (live) setRuns(r.map((run) => ({ id: run.id, at: run.at, status: run.state, line: runLine(run, group.agentName) })))
      })
      return () => { live = false }
    }
    void store.ready().then((c) => c.kithScheduleRuns(routine.botId, routine.id, 5)).then(
      (r) => { if (live) setRuns(r) },
      () => { if (live) setRuns([]) },
    )
    return () => { live = false }
  }, [])

  // ⌘S saves.
  const saveRef = useRef(save)
  saveRef.current = save
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key === 's') {
        e.preventDefault()
        void saveRef.current()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])

  const update = (change: Partial<RoutineScheduleDraft>) => setSchedule((s) => ({ ...s, ...change }))
  const shownPreview = sameDraft(checkedSchedule, schedule) ? preview : null

  const triggerFields = () => {
    switch (schedule.kind) {
      case 'cron':
        return (
          <VStack gap={8} className="routine-cron">
            <div className="routine-cron-fields">
              <Field label="Cron">
                <input
                  className="routine-input routine-cron-input"
                  value={schedule.expression}
                  placeholder="0 9 * * 1-5"
                  spellCheck={false}
                  autoCorrect="off"
                  onChange={(e) => update({ expression: e.target.value })}
                />
              </Field>
              <Field label="Time zone">
                <input className="routine-input" value={schedule.zone} placeholder="Asia/Taipei" spellCheck={false} autoCorrect="off" onChange={(e) => update({ zone: e.target.value })} />
              </Field>
            </div>
            <div className="routine-cron-preview">
              {previewError ? (
                <Text size="caption" tone="danger" className="routine-cron-error">{previewError}</Text>
              ) : shownPreview ? (
                <VStack gap={2}>
                  <Text size="caption" weight="medium">{shownPreview.summary}</Text>
                  {shownPreview.nextRunAt ? (
                    <Text size="caption" tone="secondary">
                      Next {new Date(shownPreview.nextRunAt).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })}
                    </Text>
                  ) : null}
                  {shownPreview.warning ? <Text size="caption" tone="secondary">{shownPreview.warning}</Text> : null}
                </VStack>
              ) : (
                <Text size="caption" mono tone="tertiary" className="routine-cron-hint">minute  hour  day  month  weekday</Text>
              )}
            </div>
          </VStack>
        )
      default:
        return <Text size="caption" tone="secondary" className="routine-caption">Set up by the agent. Pick Schedule to replace it.</Text>
    }
  }

  return (
    <VStack className="routine-editor">
      <ModalHeader title={routine ? 'Edit routine' : 'Set up a routine'} />
      {/* The card fits the form; it scrolls only when taller than the window allows. */}
      <fieldset className="routine-form" disabled={busy || !loaded}>
        <VStack gap={24} className="routine-form-body">
          <VStack gap={14}>
            <Field label="Name">
              <input className="routine-input" value={name} placeholder="e.g. Morning summary" onChange={(e) => setName(e.target.value)} />
            </Field>
            {group ? (
              <GroupWho model={group.model} agents={group.agents} who={who} onChange={setWho} routine={group.routine} />
            ) : !routine ? (
              <Field label="Agent">
                <select className="routine-input" value={agentBot} onChange={(e) => setAgentBot(e.target.value)}>
                  {agents.some((b) => b.id === agentBot) ? null : <option value={agentBot}>{store.bots.get(agentBot)?.name ?? agentBot}</option>}
                  {agents.map((b) => <option key={b.id} value={b.id}>{b.name}</option>)}
                </select>
              </Field>
            ) : null}
            <Field label="Task">
              <textarea className="routine-input" value={instruction} placeholder={group ? 'Describe what whoever has the role should do each time it runs.' : 'Describe what this agent should do each time it runs.'} onChange={(e) => setInstruction(e.target.value)} />
            </Field>
          </VStack>
          <VStack gap={14}>
            <Field label="When to run">
              <ChoicePicker selection={schedule.kind} options={options} onChange={(kind) => update({ kind })} fits />
            </Field>
            {loaded ? (
              triggerFields()
            ) : (
              <HStack as="span" gap={6} className="routine-loading">
                <Icon name="clock" size={12} />
                Loading schedule…
              </HStack>
            )}
          </VStack>
          {group ? null : <VStack gap={12}>
            <button className="press routine-advanced" aria-expanded={advanced} onClick={() => setAdvanced((a) => !a)}>
              Run settings
              <span className={`routine-chevron ${advanced ? 'open' : ''}`}>
                <Icon name="chevron.down" size={10} weight="semibold" />
              </span>
              <Spacer />
              {!advanced && timeout ? <Text tone="tertiary">Time limit {timeout}s</Text> : null}
            </button>
            {advanced ? (
              <VStack gap={12} className="routine-fade">
                <Field label="Time limit (seconds, optional)">
                  <input className="routine-input" value={timeout} placeholder="No limit set" inputMode="numeric" onChange={(e) => setTimeoutText(e.target.value)} />
                </Field>
                <Text size="caption" tone={limitOk ? 'secondary' : 'danger'} className="routine-caption">{limitOk ? 'A run is stopped after this long.' : 'Enter a whole number of seconds from 60 to 86400.'}</Text>
              </VStack>
            ) : null}
          </VStack>}
        </VStack>
      </fieldset>

      {routine ? (
        <VStack gap={4} className="routine-runs">
          <Text size="caption" tone="secondary">{group ? 'Last runs' : 'Recent runs'}</Text>
          {runs === null ? <Text size="caption" tone="tertiary">Loading…</Text> : runs.length === 0 ? <Text size="caption" tone="tertiary">No runs yet.</Text> : runs.map((run) => (
            <HStack key={run.id} gap={8}>
              <Text size="caption">{run.at !== null ? whenWords(run.at) : 'Unknown time'}</Text>
              <Spacer />
              <Text size="caption" tone={run.status === 'failed' ? 'danger' : 'secondary'}>{run.line ?? runResult(run.status)}</Text>
            </HStack>
          ))}
        </VStack>
      ) : null}

      <VStack gap={12} className="routine-editor-footer">
        {previewError !== null ? (
          <button className="press routine-retry" disabled={store.isOffline} onClick={() => void checkSchedule()}>
            Check schedule again
          </button>
        ) : null}
        {!loaded && error !== null ? (
          <button className="press routine-retry" onClick={() => void loadSchedule()}>
            Retry loading schedule
          </button>
        ) : null}
        {schedule.kind !== 'cron' && previewError ? <Text size="caption" tone="danger">{previewError}</Text> : null}
        {error ? (
          <HStack as="span" gap={6} align="flex-start" className="routine-error">
            <Icon name="exclamationmark.circle" size={12} className="routine-error-icon" />
            {error}
          </HStack>
        ) : null}
        {group ? <Text size="caption" tone="secondary" className="routine-caption">{group.postsLine}</Text> : null}
        {store.isOffline ? (
          <HStack as="span" gap={6} className="routine-offline">
            <Icon name="wifi.slash" size={10} />
            Connect to this computer to save your routine.
          </HStack>
        ) : null}
        <HStack gap={16}>
          {routine ? (
            <>
              <IconButton title="Remove routine" icon="trash" disabled={store.isOffline || busy} onClick={() => setConfirmDelete(true)} />
              <IconButton
                title={started ? 'Started' : 'Run now'}
                icon={started ? 'checkmark' : 'play.circle'}
                disabled={started || store.isOffline}
                onClick={async () => {
                  if (group) {
                    if (await group.model.op(routine.id, 'run')) setStarted(true)
                    else setError(group.model.error)
                    return
                  }
                  try {
                    const result = await (await store.ready()).kithRoutine(routine.botId, routine.id, 'run')
                    if (result.error) setError(result.error)
                    else setStarted(true)
                  } catch (e) {
                    setError(isUnsupportedHost(e) ? UPDATE_KITH : errorText(e))
                  }
                }}
              />
              {group ? (
                <Button disabled={store.isOffline || busy} onClick={async () => {
                  if (await group.model.op(routine.id, routine.paused ? 'resume' : 'pause')) saved()
                  else setError(group.model.error)
                }}>{routine.paused ? 'Resume' : 'Pause'}</Button>
              ) : null}
            </>
          ) : null}
          <Spacer />
          <Button disabled={!canSave} onClick={() => void save()} title="Save (⌘S)">
            {busy ? <Spinner size={12} /> : null}
            {busy ? 'Saving…' : routine ? 'Save changes' : 'Create routine'}
          </Button>
        </HStack>
      </VStack>

      <Dialog
        open={confirmDelete}
        title="Remove routine?"
        message="This removes the routine and stops its future runs. This can't be undone."
        actions={[
          {
            title: 'Remove routine',
            destructive: true,
            action: async () => {
              if (!routine) return
              if (group) {
                if (await group.model.op(routine.id, 'remove')) saved()
                else setError(group.model.error)
                return
              }
              try {
                const result = await (await store.ready()).kithRoutine(routine.botId, routine.id, 'remove')
                if (result.error) setError(result.error)
                else saved()
              } catch (e) {
                setError(isUnsupportedHost(e) ? UPDATE_KITH : errorText(e))
              }
            },
          },
        ]}
        onClose={() => setConfirmDelete(false)}
      />
    </VStack>
  )
}
