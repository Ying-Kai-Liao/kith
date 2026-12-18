import { useEffect, useRef, useState } from 'react'
import { Button, CardForm, CardSection, IconButton, Spinner } from '../../components/Controls'
import { BotAvatar } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import type { Bot } from '@shared/models'
import { Dialog, ModalHeader, SheetPage, useDismiss } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import {
  accountOf, appState, composioConnectorId, composioSlug, disconnectMessage, disconnectedButLeft, emptyApps, moreApps, removeKeyMessage,
  type AppRow, type AppsPage, type ManagedApp,
} from './composio-models'
import { useKithTools } from './kith-tools'
import {
  errorText, market, sleep,
  type ComposioConnect, type ComposioConnectionState, type ComposioStatus,
} from './market-models'
import type { HostClient } from '../../client/host-client'
import { AppLogo, ErrorText, Field, FormSheet, ItemGrid, ItemRow, ScreenHeader, SkeletonGrid, WebLink, filled } from './pieces'
import { pluginsFor, usePlugins } from './plugins'

// Apps through Composio (host/src/market/composio.rs): add a key once, connect apps with
// Composio's hosted sign-in, give them to agents, manage and disconnect them. Words are
// "agents"; connection ids, slugs and `composio-<app>` ids never reach the screen.

export { AppLogo }

const SITE = 'https://platform.composio.dev'

/** Agent names (bots on this Mac) that hold the app, for rows and dialogs. */
function useHolders() {
  const store = useStore()
  const kith = useKithTools(store)
  const holders = (slug: string) => kith.botsOf(kith.connectorHolders(composioConnectorId(slug)))
  return { kith, holders, names: (slug: string) => holders(slug).map((b) => b.name) }
}

/** The agents that have an app: overlapped faces, at most three, then "+N". */
export function FaceStack({ bots }: { bots: Bot[] }) {
  return (
    <HStack as="span" gap={0} className="composio-faces" title={bots.map((b) => b.name).join(', ')} role="img" aria-label={`Has it: ${bots.map((b) => b.name).join(', ')}`}>
      {bots.slice(0, 3).map((b) => <span key={b.id} className="composio-face"><BotAvatar bot={b} size={24} animated={false} /></span>)}
      {bots.length > 3 ? <Text as="span" size="caption" tone="secondary" className="composio-face-more">{`+${bots.length - 3}`}</Text> : null}
    </HStack>
  )
}

/** "Apps" page: the Composio catalogue, one row per app. Pushed over the Extensions catalogue. */
export function ComposioAppsPage({ back, initialSearch = '' }: { back: () => void; initialSearch?: string }) {
  const store = useStore()
  const { kith, holders } = useHolders()
  const [status, setStatus] = useState<ComposioStatus | null>(null)
  const [page, setPage] = useState<AppsPage>(emptyApps)
  const [loading, setLoading] = useState(true)
  const [loadingMore, setLoadingMore] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [search, setSearch] = useState(initialSearch)
  const [settingUp, setSettingUp] = useState(false)
  const [connecting, setConnecting] = useState<{ app: AppRow; pick: boolean } | null>(null)
  const [giving, setGiving] = useState<AppRow | null>(null)
  const [managing, setManaging] = useState<AppRow | null>(null)
  const request = useRef(0)
  /** The search the list on screen answers (a "Load more" continues that one). */
  const shown = useRef('')

  const load = async (q: string) => {
    const client = store.client
    if (!client) return
    const id = ++request.current
    shown.current = q
    setLoading(true)
    setLoadingMore(false)
    try {
      const s = await market.composioStatus(client)
      const first = s.configured ? await market.composioApps(client, q) : { items: [], next: null }
      if (request.current !== id) return
      setStatus(s)
      setPage(moreApps(emptyApps(), first.items, first.next))
      setError(null)
    } catch (e) {
      if (request.current !== id) return
      setPage(emptyApps())
      setError(errorText(e))
    } finally {
      if (request.current === id) setLoading(false)
    }
  }

  const loadMore = async () => {
    const client = store.client
    const cursor = page.next
    if (!client || !cursor || loadingMore || loading) return
    const id = request.current
    setLoadingMore(true)
    try {
      const more = await market.composioApps(client, shown.current, cursor)
      if (request.current !== id) return
      setPage((old) => moreApps(old, more.items, more.next))
      setError(null)
    } catch (e) {
      if (request.current === id) setError(errorText(e))
    } finally {
      if (request.current === id) setLoadingMore(false)
    }
  }

  const changed = () => {
    void load(shown.current)
    void pluginsFor(store).refresh()
    void kith.refreshConnectors()
  }

  useEffect(() => {
    void load(initialSearch)
    void kith.refreshConnectors()
    return () => void request.current++
  }, [])

  const configured = status?.configured === true
  const q = search.trim()

  const body = !configured && status !== null ? (
    <VStack gap={14} align="center" className="composio-setup">
      <AppLogo name="Composio" size={64} />
      <WebLink title="platform.composio.dev" url={status.keyUrl && URL.canParse(status.keyUrl) ? status.keyUrl : SITE} />
      <CardForm>
        <CardSection footer={null}>
          <Text>Connect Gmail, Slack and 1,000 more apps. Composio needs an API key from you.</Text>
          <div><Button onClick={() => setSettingUp(true)}>Add key</Button></div>
        </CardSection>
      </CardForm>
    </VStack>
  ) : loading ? (
    <SkeletonGrid />
  ) : error && page.items.length === 0 ? (
    <HStack gap={10}>
      <Text tone="danger" className="selectable">{`Couldn't load apps. ${error}`}</Text>
      <Button kind="secondary" onClick={() => void load(shown.current)}>Try again</Button>
    </HStack>
  ) : page.items.length === 0 ? (
    <Text tone="secondary">{q ? `No apps match “${q}”.` : 'No apps to show.'}</Text>
  ) : (
    <>
      <ItemGrid>
        {page.items.map((app) => {
          const state = appState(app)
          const names = holders(app.slug)
          return (
            <ItemRow
              key={app.slug}
              title={app.name}
              subtitle={state === 'signedOut' ? 'Signed out' : undefined}
              description={app.description}
              warning={state === 'signedOut'}
              icon={<AppLogo url={app.logo} name={app.name} />}
              onOpen={state === 'notConnected' ? () => setConnecting({ app, pick: true }) : () => setManaging(app)}
              trailing={state === 'notConnected' ? (
                <button className="capsule-action" onClick={(e) => { e.stopPropagation(); setConnecting({ app, pick: true }) }}>Connect</button>
              ) : state === 'signedOut' ? (
                <button className="capsule-action" onClick={(e) => { e.stopPropagation(); setConnecting({ app, pick: false }) }}>Sign in</button>
              ) : names.length ? (
                <FaceStack bots={holders(app.slug)} />
              ) : (
                <button className="capsule-action" onClick={(e) => { e.stopPropagation(); setGiving(app) }}>Give</button>
              )}
            />
          )
        })}
      </ItemGrid>
      {page.next ? (
        <HStack align="stretch" justify="center">
          <Button kind="secondary" disabled={loadingMore} onClick={() => void loadMore()}>{loadingMore ? 'Loading…' : 'Load more apps'}</Button>
        </HStack>
      ) : null}
      {error ? <Text size="footnote" tone="danger" className="selectable">{error}</Text> : null}
    </>
  )

  return (
    <SheetPage>
      <ScreenHeader
        title="Apps"
        onBack={back}
        trailing={configured ? <IconButton title="Composio key" icon="key" onClick={() => setSettingUp(true)} /> : null}
      />
      <div className="market-installed-body">
        <div className="market-scroll">
          <div className="market-page-content">
            {configured ? (
              <div className="market-search">
                <Icon name="magnifyingglass" size={13} color="var(--secondary)" />
                <input
                  value={search}
                  placeholder="Search apps"
                  aria-label="Search apps"
                  spellCheck={false}
                  onChange={(e) => setSearch(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' && !e.nativeEvent.isComposing) void load(search.trim())
                  }}
                />
                {search ? (
                  <button aria-label="Clear search" title="Clear search" className="market-search-clear" onClick={() => { setSearch(''); void load('') }}>
                    <Icon name="xmark.circle.fill" size={13} />
                  </button>
                ) : null}
              </div>
            ) : null}
            {body}
            <Text size="footnote" tone="tertiary">Apps sign in through Composio. Tools run on {store.hostName}.</Text>
          </div>
        </div>
      </div>
      <FormSheet open={settingUp} onClose={() => setSettingUp(false)}>
        <ComposioKeySheet status={status} done={(s) => { setStatus(s); void load(shown.current); void pluginsFor(store).refresh(); void kith.refreshConnectors() }} />
      </FormSheet>
      <FormSheet open={connecting !== null} onClose={() => setConnecting(null)}>
        {connecting ? <ComposioConnectSheet key={connecting.app.slug} app={connecting.app} picker={connecting.pick} done={changed} /> : null}
      </FormSheet>
      <FormSheet open={giving !== null} onClose={() => setGiving(null)}>
        {giving ? <ComposioGiveSheet key={giving.slug} app={giving} done={changed} /> : null}
      </FormSheet>
      <FormSheet open={managing !== null} onClose={() => setManaging(null)} height={720}>
        {managing ? <ComposioManageSheet key={managing.slug} app={managing} changed={changed} /> : null}
      </FormSheet>
    </SheetPage>
  )
}

/** Paste (or remove) the Composio API key; the host checks it with Composio first. */
export function ComposioKeySheet({ status, done }: { status: ComposioStatus | null; done: (s: ComposioStatus) => void }) {
  const store = useStore()
  const plugins = usePlugins(store)
  const { holders } = useHolders()
  const dismiss = useDismiss()
  const [key, setKey] = useState('')
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [confirming, setConfirming] = useState(false)

  const save = async (key: string) => {
    const client = store.client
    if (!client || saving) return
    setSaving(true)
    setError(null)
    try {
      done(await market.setComposioKey(client, key))
      dismiss()
    } catch (e) {
      setError(key ? `Composio didn't accept this key: ${errorText(e)}` : errorText(e))
    }
    setSaving(false)
  }

  const apps = plugins.installedConnectors.filter((c) => c.kind === 'composio')
  const agents = [...new Set(apps.flatMap((c) => holders(composioSlug(c.id) ?? '').map((b) => b.name)))]
  const keyUrl = status?.keyUrl && URL.canParse(status.keyUrl) ? status.keyUrl : SITE
  return (
    <SheetPage>
      <ModalHeader title="Composio" trailing={saving ? <Spinner /> : <IconButton title="Save" icon="checkmark" disabled={!key.trim()} onClick={() => void save(key.trim())} />} />
      <CardForm>
        <CardSection
          title="Composio API key"
          footer={`Composio signs in to apps for your agents. The key stays on ${store.hostName}.`}
        >
          <Field label="API key" value={key} onChange={setKey} secret placeholder={status?.configured ? 'Saved (paste to replace)' : 'ak_…'} />
          <WebLink title="Get a key at platform.composio.dev" url={keyUrl} className="small" />
        </CardSection>
        {status?.configured ? (
          <CardSection>
            <button className="market-danger-button" disabled={saving} onClick={() => setConfirming(true)}>Remove key</button>
          </CardSection>
        ) : null}
        {error ? <CardSection><ErrorText text={error} /></CardSection> : null}
      </CardForm>
      <Dialog
        open={confirming}
        title="Remove the Composio key?"
        message={removeKeyMessage(agents, apps.map((c) => c.name))}
        actions={[{ title: 'Remove key', destructive: true, action: () => void save('') }]}
        onClose={() => setConfirming(false)}
      />
    </SheetPage>
  )
}

/** Composio connection statuses that will not turn active by waiting. */
const FINISHED_BADLY = new Set(['failed', 'expired', 'inactive'])

/** Why a connect attempt stopped; `message` is Composio's own words. */
type Stopped = { kind: 'failed' } | { kind: 'timeout' } | { kind: 'unsupported'; message: string } | { kind: 'error'; message: string }

/**
 * Connects one app: Composio's sign-in page (opened here, finished anywhere), or a form for apps that
 * use a key. When it works the sheet becomes the agent picker (`picker`); a sign-in again (`picker`
 * false) goes back to where it came from (`onFinished`, or closes); a connection request card
 * (`requestId`) says which agent can use the app now.
 */
export function ComposioConnectSheet({ app, requestId, agentName, picker = true, onFinished, onBack, done }: {
  app: ManagedApp & { description?: string | null }
  requestId?: string
  /** The agent that asked for the app (a request card). */
  agentName?: string
  picker?: boolean
  /** A sign-in again returns here when it works (the manage page). */
  onFinished?: () => void
  /** Shows a Back instead of the close button (the manage page's Reconnect). */
  onBack?: () => void
  /** Once, when the sheet goes away after the app was connected. */
  done: () => void
}) {
  const store = useStore()
  const kith = useKithTools(store)
  const dismiss = useDismiss()
  const [plan, setPlan] = useState<ComposioConnect | null>(null)
  const [values, setValues] = useState<Record<string, string>>({})
  const [connected, setConnected] = useState(false)
  const [saving, setSaving] = useState(false)
  const [stopped, setStopped] = useState<Stopped | null>(null)
  const [attempt, setAttempt] = useState(0)
  /** The app is connected but the request card couldn't be updated: said inline, never as a failure. */
  const [note, setNote] = useState<string | null>(null)
  const connectedRef = useRef(false)
  const doneRef = useRef(done)
  doneRef.current = done

  const markConnected = () => {
    setValues({})
    connectedRef.current = true
    void pluginsFor(store).refresh()
    void kith.refreshConnectors()
    if (picker || requestId) setConnected(true)
    else if (onFinished) onFinished()
    else dismiss()
  }

  useEffect(() => () => {
    if (connectedRef.current) doneRef.current()
  }, [])

  /** The account is active: tell the request card (a failure there doesn't undo the connection), then move on. */
  const finish = async (client: HostClient) => {
    if (requestId) {
      try {
        await market.finishConnectionRequest(client, requestId, { connectorId: composioConnectorId(app.slug) })
      } catch (e) {
        setNote(`The request wasn't marked done: ${errorText(e)}`)
      }
    }
    markConnected()
  }

  useEffect(() => {
    let cancelled = false
    setPlan(null)
    setStopped(null)
    void (async () => {
      const client = store.client
      if (!client) return
      let plan: ComposioConnect
      try {
        plan = await market.composioConnect(client, app.slug)
      } catch (e) {
        if (!cancelled) setStopped({ kind: 'unsupported', message: errorText(e) })
        return
      }
      try {
        if (cancelled) return
        setPlan(plan)
        if (plan.status !== 'redirect' || !plan.connection) return
        if (plan.url && URL.canParse(plan.url)) window.kith.app.openExternal(plan.url)
        // Polls until the sign-in finishes (or the sheet goes away): up to 10 minutes. A few failed
        // reads in a row are a flaky network; more than that is the host's answer, shown as it is.
        let misses = 0
        for (let i = 0; i < 300; i++) {
          await sleep(2000)
          if (cancelled) return
          let state: ComposioConnectionState
          try {
            state = await market.composioConnection(client, plan.connection)
            misses = 0
          } catch (e) {
            if (cancelled) return
            if (++misses >= 3) {
              setStopped({ kind: 'error', message: errorText(e) })
              return
            }
            continue
          }
          if (cancelled) return
          if (state.status === 'active') {
            await finish(client)
            return
          }
          if (FINISHED_BADLY.has(state.status)) {
            setStopped({ kind: 'failed' })
            return
          }
        }
        setStopped({ kind: 'timeout' })
      } catch (e) {
        if (!cancelled) setStopped({ kind: 'error', message: errorText(e) })
      }
    })()
    return () => {
      cancelled = true
    }
  }, [store, app.slug, requestId, attempt])

  const submit = async () => {
    const client = store.client
    const mode = plan?.mode
    if (!client || !mode || saving) return
    setSaving(true)
    try {
      const state = await market.composioConnectFields(client, app.slug, mode, filled(values))
      if (state.status === 'active') {
        await finish(client)
      } else {
        setStopped({ kind: 'failed' })
      }
    } catch (e) {
      setStopped({ kind: 'error', message: errorText(e) })
    }
    setSaving(false)
  }

  if (connected && !requestId) return <ComposioPickerSheet app={app} title={`${app.name} is connected`} />

  const needsFields = plan?.status === 'needsFields'
  const trailing = connected
    ? <IconButton title="Done" icon="checkmark" onClick={dismiss} />
    : needsFields
      ? saving
        ? <Spinner />
        : <IconButton title="Connect" icon="checkmark" disabled={plan?.fields?.some((f) => f.required && !values[f.name]) ?? true} onClick={() => void submit()} />
      : null

  const waitingRow = (text: string) => (
    <HStack gap={8}>
      <Spinner />
      <Text tone="secondary">{text}</Text>
    </HStack>
  )
  const signInPage = plan?.url && URL.canParse(plan.url) ? plan.url : null
  const reopen = signInPage ? (
    <div>
      <Button kind="secondary" onClick={() => window.kith.app.openExternal(signInPage)}>
        <Icon name="safari" size={11} />
        Open the sign-in page again
      </Button>
    </div>
  ) : null

  return (
    <SheetPage>
      {onBack ? <ScreenHeader title={`Connect ${app.name}`} onBack={onBack} trailing={trailing} /> : <ModalHeader title={`Connect ${app.name}`} trailing={trailing} />}
      <CardForm>
        <CardSection>
          <HStack gap={14} className="market-card-header">
            <AppLogo url={app.logo} name={app.name} size={52} />
            <VStack gap={2} shrink>
              <Text size="title3" weight="semibold">{app.name}</Text>
              {app.description ? <Text size="subheadline" tone="secondary" lines={3}>{app.description}</Text> : null}
            </VStack>
          </HStack>
        </CardSection>
        {connected ? (
          <CardSection>
            <HStack as="span" gap={6} className="composio-connected">
              <Icon name="checkmark.circle.fill" size={12} />
              {agentName && !note ? `Connected. ${agentName} can use it now.` : 'Connected'}
            </HStack>
            {note ? <ErrorText text={note} /> : null}
          </CardSection>
        ) : stopped?.kind === 'unsupported' ? (
          <CardSection>
            <ErrorText text={`Composio can't sign in to ${app.name} for you yet. ${stopped.message}`} />
            <WebLink title="Set it up at platform.composio.dev" url={SITE} className="small" />
          </CardSection>
        ) : stopped ? (
          <CardSection>
            <ErrorText
              text={stopped.kind === 'failed' ? `Signing in to ${app.name} didn't finish.`
                : stopped.kind === 'timeout' ? 'Still waiting. Open the sign-in page again, or close this and try later.'
                  : stopped.message}
            />
            <HStack gap={8}>
              {stopped.kind === 'timeout' ? reopen : null}
              <Button kind="secondary" onClick={() => { setValues({}); setAttempt((n) => n + 1) }}>Try again</Button>
            </HStack>
          </CardSection>
        ) : needsFields ? (
          <CardSection footer={`Sent to Composio, which keeps it for ${app.name}.`}>
            {(plan?.fields ?? []).map((f) => (
              <VStack key={f.name} gap={4}>
                <Field label={f.label} value={values[f.name] ?? ''} secret={f.secret} placeholder={f.label} onChange={(v) => setValues((old) => ({ ...old, [f.name]: v }))} />
                {f.description ? <Text size="caption" tone="secondary">{f.description + (f.required ? '' : ' (optional)')}</Text> : null}
              </VStack>
            ))}
          </CardSection>
        ) : plan?.status === 'redirect' ? (
          <CardSection footer="This updates by itself when you're done.">
            <Text>{`Sign in to ${app.name} in your browser.`}</Text>
            {reopen}
            {waitingRow(`Waiting for ${app.name}…`)}
          </CardSection>
        ) : (
          <CardSection>{waitingRow('Getting the sign-in page…')}</CardSection>
        )}
      </CardForm>
    </SheetPage>
  )
}

/** The agent rows of a connected app: each with Add or Remove, read back from the CLI after every change. */
function AgentRows({ app, error, setError }: { app: ManagedApp; error: string | null; setError: (e: string | null) => void }) {
  const { kith, holders } = useHolders()
  const id = composioConnectorId(app.slug)
  const has = new Set(holders(app.slug).map((b) => b.id))
  const toggle = async (bot: (typeof kith.bots)[number]) => {
    setError(null)
    try {
      await (has.has(bot.id) ? kith.disconnect(bot, id) : kith.connect(bot, id))
    } catch (e) {
      setError(errorText(e))
    }
  }
  return (
    <>
      {kith.bots.length === 0 ? <Text tone="secondary">No agents yet. Create one, or install one from Extensions.</Text> : null}
      <ItemGrid>
        {kith.bots.map((bot) => {
          const on = has.has(bot.id)
          const busy = kith.isPending(bot, 'connector', id)
          return (
            <ItemRow
              key={bot.id}
              title={bot.name}
              subtitle={on ? 'Has it' : bot.description}
              icon={<BotAvatar bot={bot} size={28} animated={false} />}
              trailing={busy ? <Spinner /> : <button className="capsule-action" onClick={() => void toggle(bot)}>{on ? 'Remove' : 'Add'}</button>}
            />
          )
        })}
      </ItemGrid>
      {error ? <ErrorText text={error} /> : null}
    </>
  )
}

/** "<App> is connected / Pick the agents that should have it." */
function ComposioPickerSheet({ app, title }: { app: ManagedApp; title: string }) {
  const dismiss = useDismiss()
  const [error, setError] = useState<string | null>(null)
  return (
    <SheetPage>
      <ModalHeader title={title} trailing={<IconButton title="Done" icon="checkmark" onClick={dismiss} />} />
      <CardForm>
        <CardSection title="Who can use it?">
          <Text size="subheadline" tone="secondary">Pick the agents that should have it.</Text>
          <AgentRows app={app} error={error} setError={setError} />
        </CardSection>
      </CardForm>
    </SheetPage>
  )
}

/** "Give" on a connected app nobody has yet. */
function ComposioGiveSheet({ app, done }: { app: ManagedApp; done: () => void }) {
  const doneRef = useRef(done)
  doneRef.current = done
  useEffect(() => () => doneRef.current(), [])
  return <ComposioPickerSheet app={app} title={`Give ${app.name} to an agent`} />
}

/** A connected app: its account, who has it, Reconnect and Disconnect. */
export function ComposioManageSheet({ app: first, changed }: { app: ManagedApp; changed: () => void }) {
  const store = useStore()
  /** The app as the host has it now: Reconnect and Sign in change it under this page. */
  const [app, setApp] = useState<ManagedApp>(first)
  /** Set once the app is gone (the host's "Disconnected, but…" sentence): only grants were left. */
  const [gone, setGone] = useState<string | null>(null)
  const dismiss = useDismiss()
  const { kith, holders } = useHolders()
  const [mode, setMode] = useState<'page' | 'give' | 'signIn'>('page')
  const [confirming, setConfirming] = useState(false)
  const [disconnecting, setDisconnecting] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const signedOut = app.needsSignIn === true
  const agents = holders(app.slug)
  const id = composioConnectorId(app.slug)

  useEffect(() => void kith.refreshConnectors(), [])

  /** Reads the app again from the installed list; a missing row means it was disconnected elsewhere. */
  const reload = async () => {
    const client = store.client
    if (!client) return
    try {
      const row = (await market.connectors(client)).find((c) => c.id === id)
      if (!row) {
        changed()
        dismiss()
        return
      }
      setApp({ slug: app.slug, name: row.name, logo: row.logo, needsSignIn: row.needsSignIn, accountLabel: row.accountLabel })
    } catch {
      // The page keeps what it had; the lists refresh the next time they load.
    }
    changed()
  }

  const disconnect = async () => {
    const client = store.client
    if (!client || disconnecting) return
    setDisconnecting(true)
    setError(null)
    try {
      await market.composioDisconnect(client, app.slug)
      changed()
      dismiss()
    } catch (e) {
      // The host's sentence says whether anything changed; "Couldn't finish removing…" means part of it is gone.
      if (disconnectedButLeft(errorText(e))) {
        changed()
        setGone(errorText(e))
      } else {
        setError(errorText(e))
      }
    }
    setDisconnecting(false)
  }

  if (gone) {
    return (
      <SheetPage>
        <ModalHeader title={app.name} trailing={<IconButton title="Done" icon="checkmark" onClick={dismiss} />} />
        <CardForm>
          <CardSection>
            <ErrorText text={gone} />
            <Button kind="secondary" onClick={() => { setGone(null); void disconnect() }}>Try again</Button>
          </CardSection>
        </CardForm>
      </SheetPage>
    )
  }
  if (mode === 'give') {
    return (
      <SheetPage>
        <ScreenHeader title={`Give ${app.name} to an agent`} onBack={() => { setMode('page'); void reload() }} />
        <CardForm>
          <CardSection footer="Pick the agents that should have it.">
            <AgentRows app={app} error={error} setError={setError} />
          </CardSection>
        </CardForm>
      </SheetPage>
    )
  }
  if (mode === 'signIn') {
    return <ComposioConnectSheet app={app} picker={false} done={changed} onBack={() => setMode('page')} onFinished={() => { setMode('page'); void reload() }} />
  }

  return (
    <SheetPage>
      <ModalHeader title={app.name} trailing={<IconButton title="Done" icon="checkmark" onClick={dismiss} />} />
      <CardForm>
        <CardSection>
          <HStack gap={14} className="market-card-header">
            <AppLogo url={app.logo} name={app.name} size={64} />
            <VStack gap={2} shrink>
              <Text size="title3" weight="semibold">{app.name}</Text>
              <Text size="subheadline" tone="secondary">Through Composio</Text>
            </VStack>
          </HStack>
        </CardSection>
        {signedOut ? (
          <CardSection>
            <HStack gap={10}>
              <Icon name="exclamationmark.triangle.fill" size={16} className="composio-warning" />
              <VStack gap={2} grow>
                <Text weight="semibold" className="composio-warning">Signed out</Text>
                <Text size="subheadline" tone="secondary">{`Agents can't use ${app.name} until you sign in again.`}</Text>
              </VStack>
              <button className="capsule-action" onClick={() => setMode('signIn')}>Sign in</button>
            </HStack>
          </CardSection>
        ) : (
          <CardSection title="Account">
            <HStack gap={10}>
              <Text grow>Connected account</Text>
              <Text tone="secondary" truncate className="selectable">{accountOf(app) || 'Connected'}</Text>
            </HStack>
          </CardSection>
        )}
        <CardSection title="Who has it">
          {agents.map((bot) => (
            <HStack key={bot.id} gap={10}>
              <BotAvatar bot={bot} size={28} animated={false} />
              <Text grow>{bot.name}</Text>
              {kith.isPending(bot, 'connector', id)
                ? <Spinner />
                : <button className="capsule-action" onClick={() => void kith.disconnect(bot, id).catch((e: unknown) => setError(errorText(e)))}>Remove</button>}
            </HStack>
          ))}
          <button className="plain-row-button" style={{ gap: 8, justifyContent: 'flex-start' }} onClick={() => setMode('give')}>
            <Icon name="plus" size={13} />
            Give to an agent
          </button>
        </CardSection>
        <CardSection>
          {!signedOut ? (
            <button className="plain-row-button" style={{ gap: 8, justifyContent: 'flex-start' }} onClick={() => setMode('signIn')}>
              <Icon name="arrow.clockwise" size={13} />
              Reconnect
            </button>
          ) : null}
          <button className="market-danger-button" disabled={disconnecting} onClick={() => setConfirming(true)}>{`Disconnect ${app.name}`}</button>
        </CardSection>
        {error ? <CardSection><ErrorText text={error} /></CardSection> : null}
      </CardForm>
      <Dialog
        open={confirming}
        title={`Disconnect ${app.name}?`}
        message={disconnectMessage(app.name, agents.map((b) => b.name))}
        actions={[{ title: 'Disconnect', destructive: true, action: () => void disconnect() }]}
        onClose={() => setConfirming(false)}
      />
    </SheetPage>
  )
}
