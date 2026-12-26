// Dev-only gallery of the Mac group room's catch-up line, from static state (no host): the offer, writing, written and
// failed (and the usage refusal, and "100+"). Taken by tools/screens.mjs for the Screens run, light and dark.
// Not part of the app build.
import { createRoot } from 'react-dom/client'
import '../styles/theme.css'
import { CatchUpView } from '../views/thread/CatchUp'
import type { CatchUpState } from '../views/thread/catch-up'
import '../views/thread/thread.css'

const noop = () => {}
const summary = 'Ben is waiting for your yes on moving the launch to Thursday. Mia approved the landing copy, and coder opened the pull request for the invite page. Still open: who records the demo.'

function Scene({ title, state, partial = false }: { title: string; state: CatchUpState; partial?: boolean }) {
  return (
    <div data-shot={title} style={{ width: 640, padding: '16px 24px', background: 'var(--bg)', borderRadius: 14, boxShadow: '0 0 0 1px var(--border)', fontSize: 'var(--text-body)', color: 'var(--text)' }}>
      <div style={{ padding: '9px 13px', width: 'fit-content', borderRadius: 18, background: 'var(--border)' }}>Ben: @Kai can we move the launch to Thursday? Nobody has picked up the demo recording yet.</div>
      <CatchUpView offer={{ count: partial ? 100 : 23, partial }} state={state} total={null} start={noop} />
    </div>
  )
}

createRoot(document.getElementById('root')!).render(
  <div style={{ padding: 24, display: 'flex', flexDirection: 'column', gap: 20, width: 700 }}>
    <Scene title="offer" state={{ kind: 'offer' }} />
    <Scene title="offer-100" state={{ kind: 'offer' }} partial />
    <Scene title="writing" state={{ kind: 'writing' }} />
    <Scene title="written" state={{ kind: 'written', text: summary, count: 23 }} />
    <Scene title="failed" state={{ kind: 'failed', why: null }} />
    <Scene title="over-limit" state={{ kind: 'failed', why: 'Over your usage limit.' }} />
  </div>,
)
