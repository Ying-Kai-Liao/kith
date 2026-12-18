import { useEffect, useRef, useState } from 'react'
import type { Entry } from '@shared/models'
import { connectButton, connectCaption, connectFailure, connectOf, connectPhase, connectTitle, filledFields, IDLE, POLL_MS, POLL_TRIES, type ConnectLocal, type ConnectPhase, type ConnectRequest } from '@shared/connect-card'
import { Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { AppLogo } from '../marketplace/pieces'
import type { BotStore } from '../../store/bot-store'
import './secret-card.css'
import './connect-card.css'

/** The fields a key app takes (connectStart's needsFields). */
export interface ConnectField {
  name: string
  label: string
  secret: boolean
  required: boolean
}

interface ViewProps {
  connect: ConnectRequest
  phase: ConnectPhase
  /** The asking agent's name. */
  agent: string
  /** The computer's name, for the offline line. */
  computer: string | null
  failed: 'offline' | 'general' | null
  fields: ConnectField[]
  /** The option being sent (a grant), or null. */
  answering: string | null
  onConnect: () => void
  onNotNow: () => void
  onCancel: () => void
  onSubmitFields: (values: Record<string, string>) => void
}

/** The card as drawn, from a phase alone: the live card and the dev scenes both use it. */
export function ConnectCardView({ connect, phase, agent, computer, failed, fields, answering, onConnect, onNotNow, onCancel, onSubmitFields }: ViewProps) {
  const [values, setValues] = useState<Record<string, string>>({})
  // Typed values leave only in submit; nothing typed stays once the form is gone.
  useEffect(() => {
    if (phase !== 'fields') setValues({})
  }, [phase])
  const logo = (size: number) => <AppLogo url={connect.logo} name={connect.title} size={size} />

  if (phase === 'connected' || phase === 'declined') {
    return (
      <section className="connect-card connect-card-done" aria-label={`${connect.title} ${phase === 'connected' ? 'connected' : 'not connected'}`}>
        {logo(24)}
        <Text weight="semibold">{connect.title}</Text>
        {phase === 'connected' ? (
          <HStack as="span" gap={4} className="connect-card-state">
            <Icon name="checkmark" size={12} />
            <Text size="subheadline" tone="secondary">Connected</Text>
          </HStack>
        ) : (
          <Text size="subheadline" tone="secondary" className="connect-card-state">Not connected</Text>
        )}
      </section>
    )
  }

  const busy = answering !== null
  const filled = filledFields(values)
  const complete = fields.every((f) => !f.required || filled[f.name])
  return (
    <section className="connect-card" aria-label={connectTitle(connect, agent)}>
      <HStack gap={12} className="connect-card-head">
        {logo(46)}
        <VStack gap={2} shrink>
          <Text weight="semibold" className="connect-card-title">{connectTitle(connect, agent)}</Text>
          {connect.why ? <Text size="subheadline" tone="secondary" lines={2}>{connect.why}</Text> : null}
        </VStack>
      </HStack>
      {phase === 'fields' ? (
        <div className="secret-card-form">
          {fields.map((f) => (
            <label key={f.name} className="secret-card-field">
              <Text size="caption" tone="secondary">{f.label}</Text>
              <input
                className="secret-card-input"
                type={f.secret ? 'password' : 'text'}
                autoComplete="off"
                spellCheck={false}
                value={values[f.name] ?? ''}
                onChange={(e) => setValues((old) => ({ ...old, [f.name]: e.target.value }))}
              />
            </label>
          ))}
        </div>
      ) : null}
      {phase === 'connecting' ? (
        <HStack gap={8} className="connect-card-wait">
          <Spinner size={16} />
          <Text size="footnote" tone="secondary" grow>Finish signing in in the browser.</Text>
          <button type="button" className="connect-card-quiet" onClick={onCancel}>Cancel</button>
        </HStack>
      ) : (
        <HStack gap={12} className="connect-card-actions">
          <button
            type="button"
            className="connect-card-primary"
            disabled={busy || (phase === 'fields' && !complete)}
            onClick={phase === 'fields' ? () => onSubmitFields(filled) : onConnect}
          >
            {phase === 'fields' ? 'Connect' : connectButton(connect, phase)}
            {answering === 'connect' ? <Spinner size={12} /> : null}
          </button>
          <button type="button" className="connect-card-quiet" disabled={busy} onClick={phase === 'fields' ? onCancel : onNotNow}>
            {phase === 'fields' ? 'Cancel' : 'Not now'}
          </button>
        </HStack>
      )}
      {phase === 'failed' && failed ? (
        <Text size="footnote" tone="danger" className="connect-card-failure">{connectFailure(connect, failed, computer)}</Text>
      ) : phase !== 'connecting' ? (
        <Text size="footnote" tone="secondary">{connectCaption(connect, agent)}</Text>
      ) : null}
    </section>
  )
}

/** The card on a real entry: a grant answers the permission, a sign-in opens the browser and checks until the host settles it. */
export function ConnectCard({ entry, store, agent }: { entry: Entry; store: BotStore; agent: string }) {
  const connect = connectOf(entry)!
  const [local, setLocal] = useState<ConnectLocal>(IDLE)
  const [fields, setFields] = useState<{ mode: string; list: ConnectField[] }>({ mode: '', list: [] })
  // One start at a time: a second tap while the first is on its way does nothing.
  const starting = useRef(false)
  // Bumped to stop the poll (cancel, settled, unmount).
  const run = useRef(0)
  const live = useRef(entry)
  live.current = entry
  const phase = connectPhase(entry, local)
  const settled = phase === 'connected' || phase === 'declined'

  const stop = () => { run.current++ }
  useEffect(() => stop, [])
  useEffect(() => {
    if (settled) {
      stop()
      starting.current = false
    }
  }, [settled])

  const fail = (error: unknown) => {
    stop()
    starting.current = false
    // A refusal says no; an unreachable host is the computer's trouble, and the line names it.
    setLocal({ connecting: false, fields: false, failed: store.isOffline || isTransient(error) ? 'offline' : 'general' })
  }

  /** Reads the sign-in back every few seconds, and when the app regains focus, until the host settles it. Bounded. */
  const poll = async () => {
    const mine = ++run.current
    const check = async () => {
      const next = await store.connectCheck(live.current)
      return next ? connectPhase(next, IDLE) === 'connected' || connectPhase(next, IDLE) === 'declined' : false
    }
    const onFocus = () => { if (run.current === mine) void check().catch(() => {}) }
    window.addEventListener('focus', onFocus)
    try {
      let misses = 0
      for (let i = 0; i < POLL_TRIES; i++) {
        await new Promise((r) => setTimeout(r, POLL_MS))
        if (run.current !== mine) return
        try {
          if (await check()) return
          misses = 0
        } catch (error) {
          // A few failed reads in a row are a flaky network; more than that is the host's answer.
          if (++misses >= 3) return run.current === mine ? fail(error) : undefined
        }
      }
      if (run.current === mine) fail(new Error('timeout'))
    } finally {
      window.removeEventListener('focus', onFocus)
    }
  }

  const connectNow = async () => {
    if (starting.current) return
    starting.current = true
    setLocal({ ...IDLE })
    if (connect.plan === 'grant') {
      // One tap: the answer is the grant. The entry's update follows on the events stream.
      store.respond(entry, 'connect')
      starting.current = false
      return
    }
    try {
      const res = await store.connectStart(entry)
      if (res.status === 'redirect' && res.url && URL.canParse(res.url)) {
        window.kith.app.openExternal(res.url)
        setLocal({ connecting: true, fields: false, failed: null })
        void poll()
      } else if (res.status === 'needsFields') {
        setFields({ mode: res.mode ?? '', list: fieldsOf(res.fields) })
        setLocal({ connecting: false, fields: true, failed: null })
        starting.current = false
      } else if (res.status === 'done') {
        starting.current = false
      } else {
        throw new Error('The host did not know that answer.')
      }
    } catch (error) {
      fail(error)
    }
  }

  const submitFields = async (values: Record<string, string>) => {
    if (starting.current) return
    starting.current = true
    setLocal({ connecting: true, fields: false, failed: null })
    try {
      const next = await store.connectFields(entry, fields.mode, values)
      const done = next ? connectPhase(next, IDLE) : null
      if (done === 'connected' || done === 'declined') return
      void poll()
    } catch (error) {
      fail(error)
    }
  }

  const cancel = () => {
    stop()
    starting.current = false
    setLocal(IDLE)
  }

  return (
    <ConnectCardView
      connect={connect}
      phase={phase}
      agent={agent}
      computer={store.hostName || null}
      failed={local.failed}
      fields={fields.list}
      answering={store.answering.get(entry.id) ?? null}
      onConnect={() => void connectNow()}
      onNotNow={() => store.respond(entry, 'deny')}
      onCancel={cancel}
      onSubmitFields={(v) => void submitFields(v)}
    />
  )
}

/** The host's fields as a list of what the form needs; anything unreadable is left out. */
function fieldsOf(raw: unknown): ConnectField[] {
  if (!Array.isArray(raw)) return []
  return raw.flatMap((f): ConnectField[] => {
    const o = f as Record<string, unknown>
    if (typeof o?.name !== 'string') return []
    return [{ name: o.name, label: typeof o.label === 'string' && o.label ? o.label : o.name, secret: o.secret !== false, required: o.required !== false }]
  })
}

const isTransient = (error: unknown) => !!error && typeof error === 'object' && (error as { isTransient?: boolean }).isTransient === true
