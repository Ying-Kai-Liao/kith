// The project page's frame: the bar over it and the box under it. Props only, so the gallery draws them without a host.
import { useRef, useState, type ReactNode } from 'react'
import { LiveBot } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import { AnchoredMenu, type MenuItem } from '../../components/Overlay'
import type { BotStore } from '../../store/bot-store'
import type { Who } from './ProjectPage'

export function Bar({ name, line, faces, menu, onBack }: { name: string; line: ReactNode; faces: Who[]; menu: () => MenuItem[]; onBack: () => void }) {
  const [open, setOpen] = useState(false)
  const anchor = useRef<HTMLButtonElement>(null)
  return (
    <header className="pj-bar drag">
      <div className="pj-bar-in">
        <button className="pj-back press no-drag" aria-label="Back" onClick={onBack}>
          <Icon name="chevron.left" size={15} weight="semibold" />
        </button>
        <div className="pj-bar-text">
          <b>{name}</b>
          <small>
            {faces.length ? <span className="pj-faces">{faces.map((f, i) => <span key={f.name + i}><LiveBot face={f.face} color={f.color} size={16} id={f.name} animated={false} /></span>)}</span> : null}
            {line}
          </small>
        </div>
        <button ref={anchor} className="pj-menu press no-drag" aria-label="More" aria-haspopup="menu" onClick={() => setOpen(true)}>
          <Icon name="ellipsis" size={15} />
        </button>
      </div>
      <AnchoredMenu open={open} onClose={() => setOpen(false)} anchor={anchor} items={menu} />
    </header>
  )
}

/** "Ask about <project>…": a message to the agent the page names, filed in this project. */
export function Dock({ project, to, placeholder, onSent }: {
  project: string
  to: { store: BotStore; botId: string } | null
  placeholder: string
  onSent: (store: BotStore, botId: string) => void
}) {
  const [text, setText] = useState('')
  const [busy, setBusy] = useState(false)
  const send = async () => {
    const body = text.trim()
    if (!to || !body || busy) return
    setBusy(true)
    try {
      await to.store.workProjects.send(to.botId, body, project)
      setText('')
      onSent(to.store, to.botId)
    } finally {
      setBusy(false)
    }
  }
  return (
    <div className="pj-dock">
      <div className="pj-dock-fade" />
      <div className="pj-dock-box kith-glass">
        <input value={text} disabled={!to} placeholder={placeholder} aria-label={placeholder} onChange={(e) => setText(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && !e.nativeEvent.isComposing && void send()} />
        <button className="pj-dock-send press" aria-label="Send" disabled={!to || !text.trim() || busy} onClick={() => void send()}>
          <Icon name="arrow.up" size={13} weight="semibold" />
        </button>
      </div>
    </div>
  )
}
