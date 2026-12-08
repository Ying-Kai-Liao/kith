import { useEffect, useMemo, useState, type ReactNode } from 'react'
import drive from '../assets/google-drive.svg'
import { Button, Spinner, Switch } from '../components/Controls'
import { Icon } from '../components/Icon'
import { SkyPatch } from '../components/kith/BotAvatar'
import { Dialog, ModalHeader, Sheet } from '../components/Overlay'
import { useModel } from '../lib/observable'
import type { BotStore } from '../store/bot-store'
import { AgentFace } from '../views/people/AgentFace'
import { OwnAccountsModel, type AccountsDeps } from './own-accounts'
import {
  accountAction, accountLine, agentList, askOwnerDraft, connectLines, GOOGLE_CONNECTIONS_URL, mockSharedWithYou, ownerDecidesLine,
  removedLine, serviceName, sharedAgentRows, useWithRows, yourAccountsFoot, type AccountRow, type SharedWithYouProvider,
} from './shared-with-you'

/** The host calls of the page, on the owner's computer this account was shared. */
export function accountsDepsFor(store: Pick<BotStore, 'ready'>): AccountsDeps {
  return {
    myAccounts: async () => (await store.ready()).myAccounts(),
    connect: async (connector) => (await store.ready()).myAccountConnect(connector),
    use: async (agent, connector, on) => (await store.ready()).myAccountUse(agent, connector, on),
    disconnect: async (connector) => (await store.ready()).myAccountDisconnect(connector),
    // No `noopener` feature: it makes window.open answer null, which reads as a blocked tab.
    open: (url) => {
      const w = window.open(url, '_blank')
      if (w) w.opener = null
      return !!w
    },
  }
}

/** The list's one row: opens "Shared with you" in the main column. */
export function SharedWithYouRow({ selected, onOpen }: { selected: boolean; onOpen: () => void }) {
  return (
    <button className={`web-chat web-shared-row ${selected ? 'selected' : ''}`} onClick={onOpen}>
      <span>Shared with you</span>
      <Icon name="chevron.right" size={12} color="var(--secondary)" />
    </button>
  )
}

/** What the owner shared with this account on one computer: who from, the agents, and the account's own accounts. */
export function SharedWithYouPage({ ownerName, store, model: given, provider = mockSharedWithYou, computerId, onBack, onAskOwner }: {
  computerId: string
  /** The owner as the person knows them, "Kai". */
  ownerName: string
  store: Pick<BotStore, 'ready' | 'granted' | 'hostName'>
  /** A model already made (the screens gallery and tests). */
  model?: OwnAccountsModel
  provider?: SharedWithYouProvider
  onBack: () => void
  /** Opens the chat with the owner with a draft that isn't sent; false when there is no such chat here. */
  onAskOwner?: (draft: string) => boolean
}) {
  const model = useMemo(() => given ?? new OwnAccountsModel(accountsDepsFor(store)), [given, store])
  useModel(model)
  const [account, setAccount] = useState<string | null>(null)
  const [connecting, setConnecting] = useState<string | null>(null)
  const [asked, setAsked] = useState<string | null>(null)
  const [confirmOut, setConfirmOut] = useState<string | null>(null)
  const rows = sharedAgentRows(store.granted ?? [])
  const nameOf = (agent: string) => rows.find((r) => r.key === agent)?.name ?? agent
  const computer = store.hostName ?? ownerName
  const view = model.view

  useEffect(() => {
    if (given) return
    void model.refresh()
    const again = () => void model.refresh()
    window.addEventListener('focus', again)
    return () => window.removeEventListener('focus', again)
  }, [model, given])
  // While Google is open in the other tab, the page asks the host until it is done.
  useEffect(() => {
    if (!model.polling || given) return
    const t = setInterval(() => void model.tick(), 2500)
    return () => clearInterval(t)
  }, [model, model.polling, given])
  useEffect(() => {
    if (!model.toast) return
    const t = setTimeout(() => model.clearToast(), 4000)
    return () => clearTimeout(t)
  }, [model, model.toast])

  const rooms = provider.rooms(computerId)
  const open = account ? view.rows.find((r) => r.connector === account) ?? null : null

  const ask = (row: AccountRow) => {
    const first = view.allowed[0] ?? model.data?.agents[0]?.agent ?? 'it'
    const draft = askOwnerDraft(nameOf(first), row.name)
    if (onAskOwner?.(draft)) return setAsked(null)
    // No chat with the owner on this browser: the draft goes to the clipboard instead.
    setAsked(draft)
    void navigator.clipboard?.writeText(draft).catch(() => {})
  }
  const act = (row: AccountRow) => {
    const a = accountAction(row.state)
    if (a === 'Connect' || a === 'Sign in' || a === 'Try again') setConnecting(row.connector)
    else if (a === 'Ask') ask(row)
  }

  return (
    <div className="web-page" data-screen="shared-with-you">
      <button className="web-back web-page-back" onClick={account ? () => setAccount(null) : onBack}>
        <Icon name="chevron.left" size={16} weight="semibold" />
        <span>{account ? ownerName : 'Chats'}</span>
      </button>

      {open ? (
        <AccountPage
          row={open}
          owner={ownerName}
          computer={computer}
          model={model}
          uses={useWithRows(model.data, open, nameOf).map((u) => ({ ...u, on: u.allowed && model.isOn(u.agent, open.connector) }))}
          onSignIn={() => setConnecting(open.connector)}
          onAsk={() => ask(open)}
          onDisconnect={() => setConfirmOut(open.connector)}
        />
      ) : (
        <>
          <section className="web-page-head-owner">
            <SkyPatch id={ownerName} size={56} />
            <p className="web-page-line"><strong>From {ownerName}</strong></p>
            <p className="web-fine">{`On ${computer} · ${ownerName} pays`}</p>
          </section>
          <section className="web-page-section">
            <h2 className="web-page-head">Agents</h2>
            {rows.length === 0 && rooms.length === 0 ? <p className="web-fine">Nothing shared with you yet.</p> : null}
            <ul className="web-page-list">
              {rows.map((r) => (
                <li key={r.key} className="web-agent-row">
                  <AgentFace agent={r.key} size={32} />
                  <span className="web-acct-text">
                    <span className="web-acct-name">{r.name}</span>
                    {r.level ? <span className="web-acct-sub">{r.level}</span> : null}
                  </span>
                </li>
              ))}
              {rooms.map((n) => (
                <li key={`room:${n}`}>
                  <span>{n}</span>
                  <span className="web-level">Room</span>
                </li>
              ))}
            </ul>
          </section>
          {model.gone ? <p className="web-page-note" role="status">{removedLine(ownerName)} <a href={GOOGLE_CONNECTIONS_URL} target="_blank" rel="noreferrer">Check at Google</a></p> : null}
          {view.visible && !model.gone ? (
            <section className="web-page-section" data-screen="your-accounts">
              <h2 className="web-page-head">Your accounts</h2>
              <ul className="web-page-list web-acct-list">
                {view.rows.map((row) => <AccountListRow key={row.connector} row={row} owner={ownerName} onOpen={() => setAccount(row.connector)} onAct={() => act(row)} />)}
              </ul>
              <p className="web-fine">{view.rows.some((r) => r.state === 'off') ? ownerDecidesLine(ownerName) : yourAccountsFoot(ownerName)}</p>
              {asked ? <p className="web-fine" role="status">{`Copied. Paste it in a message to ${ownerName}: ${asked}`}</p> : null}
            </section>
          ) : null}
        </>
      )}
      {model.error ? <p className="web-error" role="alert">{model.error}</p> : null}
      {model.toast ? <div className="web-toast" role="status">{model.toast}</div> : null}

      <ConnectDialog
        connector={connecting}
        model={model}
        owner={ownerName}
        computer={computer}
        agents={model.data?.agents.filter((a) => a.allowed).map((a) => a.agent) ?? []}
        nameOf={nameOf}
        onClose={() => { setConnecting(null); model.dismiss() }}
      />
      <Dialog
        open={confirmOut !== null}
        title={`Disconnect ${confirmOut ? serviceName(confirmOut) : ''}?`}
        message={`${ownerName}'s agents stop reading it now, and the sign-in is deleted from ${ownerName}'s side.`}
        actions={[{ title: 'Disconnect', destructive: true, action: () => { const c = confirmOut; if (c) void model.disconnect(c).then((ok) => ok && setAccount(null)) } }]}
        onClose={() => setConfirmOut(null)}
      />
    </div>
  )
}

function Logo({ size = 40 }: { size?: number }) {
  return <img className="web-acct-logo" src={drive} alt="" width={size} height={size} />
}

function AccountListRow({ row, owner, onOpen, onAct }: { row: AccountRow; owner: string; onOpen: () => void; onAct: () => void }) {
  const action = accountAction(row.state)
  const line = accountLine(row, owner)
  const label = action === 'Ask' ? `Ask ${owner}` : action
  // A sign-in that didn't finish has no account page: its button is Try again.
  const opens = row.state === 'connected' || row.state === 'signedOut' || row.state === 'off'
  return (
    <li className="web-acct-row" data-state={row.state}>
      <button className="web-acct-main" onClick={opens ? onOpen : undefined} disabled={!opens}>
        <Logo />
        <span className="web-acct-text">
          <span className="web-acct-name">{row.name}</span>
          <span className={`web-acct-sub${row.state === 'signedOut' || row.state === 'failed' ? ' warn' : ''}`}>{line}</span>
        </span>
      </button>
      {row.state === 'connecting' ? <Spinner size={14} /> : label ? <button className="web-acct-pill" onClick={onAct}>{label}</button> : <Icon name="chevron.right" size={12} color="var(--secondary)" />}
    </li>
  )
}

function AccountPage({ row, owner, computer, model, uses, onSignIn, onAsk, onDisconnect }: {
  row: AccountRow
  owner: string
  computer: string
  model: OwnAccountsModel
  uses: ReturnType<typeof useWithRows>
  onSignIn: () => void
  onAsk: () => void
  onDisconnect: () => void
}) {
  const signedOut = row.state === 'signedOut'
  const tone = row.state === 'connected' ? 'ok' : signedOut ? 'warn' : 'off'
  const kept: { icon: string; head: ReactNode; sub: string }[] = [
    { icon: 'lock.shield', head: 'Read only', sub: 'No changing or deleting' },
    { icon: 'key', head: 'Sign-in', sub: `In ${owner}'s Composio account` },
    { icon: 'desktopcomputer', head: 'What agents read', sub: `Saved on ${owner}'s ${computer}` },
  ]
  return (
    <div className="web-acct-page" data-screen="account">
      <div className="web-acct-head">
        <Logo size={64} />
        <h1 className="web-page-title">{row.name}</h1>
        <p className="web-state-line"><span className={`web-dot ${tone}`} aria-hidden />{row.state === 'connected' ? `Connected · ${row.email ?? 'your account'}` : signedOut ? 'Signed out' : `${owner} turned this off`}</p>
      </div>
      {signedOut ? (
        <div className="web-page-note" role="alert">
          <strong>{`${row.name} signed out`}</strong>
          {/* Only the agents actually switched on are named: the others couldn't read it anyway. */}
          <span>{`${agentList(uses.filter((u) => u.on).map((u) => u.name)) || 'Agents'} can't read your ${row.name === 'Google Drive' ? 'Drive' : row.name} until you sign in again.`}</span>
          <button className="web-acct-pill" onClick={onSignIn}>Sign in</button>
        </div>
      ) : null}
      {row.state === 'off' ? (
        <div className="web-page-note" role="status">
          <span>{ownerDecidesLine(owner)}</span>
          <button className="web-acct-pill" onClick={onAsk}>{`Ask ${owner}`}</button>
        </div>
      ) : null}
      <section className="web-page-section">
        <h2 className="web-page-head">Use with</h2>
        <ul className="web-page-list">
          {uses.map((u) => (
            <li key={u.agent} className="web-acct-use">
              <AgentFace agent={u.agent} size={28} />
              <span className="web-acct-name web-grow">{u.name}</span>
              {u.allowed ? <Switch className="ink" on={u.on} label={`Use with ${u.name}`} onChange={(on) => void model.setUse(u.agent, row.connector, on)} /> : <span className="web-fine">{`${owner} hasn't allowed it`}</span>}
            </li>
          ))}
        </ul>
      </section>
      <section className="web-page-section">
        <h2 className="web-page-head">{"Where it's kept"}</h2>
        <ul className="web-page-list web-kept">
          {kept.map((k) => (
            <li key={k.head as string}>
              <Icon name={k.icon} size={18} color="var(--secondary)" />
              <span className="web-acct-text web-grow"><span className="web-acct-name">{k.head}</span><span className="web-acct-sub">{k.sub}</span></span>
            </li>
          ))}
          <li>
            <Icon name="globe" size={18} color="var(--secondary)" />
            <a className="web-acct-text web-grow web-ext" href={GOOGLE_CONNECTIONS_URL} target="_blank" rel="noreferrer">
              <span className="web-acct-name">Remove access at Google</span>
              <span className="web-acct-sub">In your Google Account</span>
            </a>
            <Icon name="arrow.up.right.square" size={16} color="var(--secondary)" />
          </li>
        </ul>
        <p className="web-fine">{`${owner} could open your ${row.name === 'Google Drive' ? 'Drive' : row.name} through Composio. Disconnect any time.`}</p>
      </section>
      <Button kind="secondary" className="web-wide web-danger" onClick={onDisconnect}>{`Disconnect ${row.name}`}</Button>
    </div>
  )
}

/** Connect as a dialog: what the agents get, Use with, then Google in a new tab and the waiting, done and failed states. */
function ConnectDialog({ connector, model, owner, computer, agents, nameOf, onClose }: {
  connector: string | null
  model: OwnAccountsModel
  owner: string
  computer: string
  agents: string[]
  nameOf: (agent: string) => string
  onClose: () => void
}) {
  const [off, setOff] = useState<string[]>([])
  const phase = model.phase
  const service = connector ? serviceName(connector) : ''
  const on = agents.filter((a) => !off.includes(a))
  // The copy follows the switches left on.
  const lines = connectLines(on.map(nameOf), service, owner, computer)
  const form = phase.kind === 'idle' || phase.kind === 'refused' || phase.kind === 'starting'
  const icons = { read: 'eye', chats: 'bubble.left', kept: 'desktopcomputer' } as const
  return (
    <Sheet open={connector !== null} onClose={onClose} width={400}>
      <div className="web-connect" data-screen="connect" data-phase={phase.kind}>
        <ModalHeader title={`Connect ${service}`} onClose={onClose} />
        <div className="web-acct-head">
          <Logo size={64} />
          <h2 className="web-page-title">{phase.kind === 'done' ? `Connected. ${agentList(phase.agents.map(nameOf)) || 'Agents'} can read your Drive now.` : phase.kind === 'failed' ? `Signing in to ${service} didn't finish.` : phase.kind === 'off' ? `${owner} turned this off` : lines.title}</h2>
        </div>
        {form ? (
          <>
            <ul className="web-page-list web-connect-lines">
              {(['read', 'chats', 'kept'] as const).map((k) => (
                <li key={k}>
                  <Icon name={icons[k]} size={18} color="var(--secondary)" />
                  <span className="web-acct-text web-grow"><strong>{lines[k].head}</strong><span className="web-fine">{lines[k].body}</span></span>
                </li>
              ))}
            </ul>
            <section className="web-page-section">
              <h3 className="web-page-head">Use with</h3>
              <ul className="web-page-list">
                {agents.map((a) => (
                  <li key={a} className="web-acct-use">
                    <AgentFace agent={a} size={28} />
                    <span className="web-acct-name web-grow">{nameOf(a)}</span>
                    <Switch className="ink" on={!off.includes(a)} label={`Use with ${nameOf(a)}`} onChange={(v) => setOff(v ? off.filter((x) => x !== a) : [...off, a])} />
                  </li>
                ))}
              </ul>
            </section>
            <p className="web-fine">{lines.fine}</p>
            {phase.kind === 'refused' ? <p className="web-error" role="alert">{phase.text}</p> : null}
            <div className="web-buttons web-buttons-end">
              <Button kind="secondary" onClick={onClose}>Not now</Button>
              <Button className="web-ink" disabled={phase.kind === 'starting' || !connector || agents.length === 0} onClick={() => connector && void model.beginConnect(connector, on)}>{phase.kind === 'starting' ? 'Opening…' : 'Continue to Google'}</Button>
            </div>
          </>
        ) : null}
        {phase.kind === 'waiting' ? (
          <div className="web-connect-wait" role="status">
            <p>Finish signing in on the Google tab.</p>
            <p className="web-fine">This updates by itself when you're done.</p>
            {model.tooLong ? <p className="web-fine">Still waiting. Open the sign-in page again, or close this and try later.</p> : <Spinner size={16} />}
            {phase.blocked ? <p className="web-fine">Your browser blocked the Google tab.<br /><a href={phase.url} target="_blank" rel="noreferrer">Open the sign-in page</a></p> : <button className="web-link" onClick={() => model.reopen()}>Open the sign-in page again</button>}
          </div>
        ) : null}
        {phase.kind === 'done' ? (
          <div className="web-connect-wait" role="status">
            <p className="web-fine">{phase.failedUse ? "Couldn't turn this on for every agent. Use the switches on the account page." : 'Read only'}</p>
            <div className="web-buttons web-buttons-end">
              <Button className="web-ink" onClick={onClose}>Done</Button>
            </div>
          </div>
        ) : null}
        {phase.kind === 'failed' ? (
          <div className="web-connect-wait" role="alert">
            <p className="web-fine">Nothing was connected.</p>
            <div className="web-buttons web-buttons-end">
              <Button kind="secondary" onClick={onClose}>Not now</Button>
              <Button className="web-ink" onClick={() => model.dismiss()}>Try again</Button>
            </div>
          </div>
        ) : null}
        {phase.kind === 'off' ? (
          <div className="web-connect-wait" role="status">
            <p className="web-fine">{ownerDecidesLine(owner)}</p>
            <Button kind="secondary" className="web-wide" onClick={onClose}>Close</Button>
          </div>
        ) : null}
      </div>
    </Sheet>
  )
}
