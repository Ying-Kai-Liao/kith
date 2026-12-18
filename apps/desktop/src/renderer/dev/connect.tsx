// Dev-only gallery of the Connect card, one scene per state, from static demo data (no host).
// Taken by tools/screens.mjs for the Screens run, light and dark. Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import type { ConnectPhase, ConnectRequest } from '@shared/connect-card'
import { ConnectCardView } from '../views/thread/ConnectCard'
import '../views/thread/secret-card.css'
import '../views/thread/connect-card.css'

const base: ConnectRequest = { service: 'linear', title: 'Linear', logo: null, kind: 'composio', plan: 'signin', agent: 'Personal', why: 'To read your open issues and put the ones due this week in your morning note.', account: 'kai@example.com', state: 'pending' }
const grant: ConnectRequest = { ...base, plan: 'grant' }
const noop = () => {}

function Scene({ label, connect, phase, failed = null, answering = null }: { label: string; connect: ConnectRequest; phase: ConnectPhase; failed?: 'offline' | 'general' | null; answering?: string | null }) {
  return (
    <div style={{ margin: '0 24px 20px', maxWidth: 560 }}>
      <div style={{ fontSize: 11, opacity: 0.6, marginBottom: 6 }}>{label}</div>
      <ConnectCardView connect={connect} phase={phase} agent="Personal" computer="Studio Mac" failed={failed} fields={[]} answering={answering} onConnect={noop} onNotNow={noop} onCancel={noop} onSubmitFields={noop} />
    </div>
  )
}

createRoot(document.getElementById('root')!).render(
  <div style={{ paddingTop: 24 }}>
    <Scene label="Waiting, sign-in" connect={base} phase="waiting" />
    <Scene label="Waiting, grant" connect={grant} phase="waiting" />
    <Scene label="Grant, sending" connect={grant} phase="waiting" answering="connect" />
    <Scene label="Connecting" connect={base} phase="connecting" />
    <Scene label="Connected" connect={base} phase="connected" />
    <Scene label="Failed" connect={base} phase="failed" failed="general" />
    <Scene label="Failed, offline" connect={base} phase="failed" failed="offline" />
    <Scene label="Not now" connect={base} phase="declined" />
  </div>,
)
