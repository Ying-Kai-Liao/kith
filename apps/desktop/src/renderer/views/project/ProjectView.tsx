import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import type { Target } from '../../../shared/blocks-contract.gen.ts'
import { LiveBot } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import { AnchoredMenu, type MenuItem } from '../../components/Overlay'
import { useModels } from '../../lib/observable'
import type { ProjectRef } from '../../store/app-model'
import { StoreContext, useApp } from '../../store/context'
import type { BotStore } from '../../store/bot-store'
import { RoomView } from '../thread/RoomView'
import { faceOfBot, findBot, resolver } from './agents'
import { barAgents, choosePage, topicCount, type Page } from './model'
import { ProjectPageBody, TopicsSection, type PageHost, type Who } from './ProjectPage'
import { TopicList, type TopicItem } from './TopicList'
import './project.css'

interface Answer {
  store: BotStore
  page: Page | null
}

/** What the page's host reads for a project: every owner computer's Work and its `projectPage`, again on focus. */
function useProjectAnswers(project: string, stores: BotStore[]) {
  const [got, setGot] = useState<{ project: string; answers: Answer[]; tick: number } | null>(null)
  const [tick, setTick] = useState(0)
  const key = stores.map((s) => s.computer.id).join()
  useEffect(() => {
    let alive = true
    const read = async () => {
      await Promise.all(stores.map((s) => s.workProjects.load()))
      const answers = await Promise.all(stores.map(async (store) => ({ store, page: await store.workProjects.page(project) })))
      if (alive) setGot({ project, answers, tick })
    }
    void read()
    const focus = () => setTick((n) => n + 1)
    window.addEventListener('focus', focus)
    return () => {
      alive = false
      window.removeEventListener('focus', focus)
    }
  }, [project, key, tick]) // eslint-disable-line react-hooks/exhaustive-deps
  // Another project's answer is no answer: a quick switch never shows the previous page.
  return { answers: got?.project === project ? got.answers : null, reload: () => setTick((n) => n + 1) }
}

function Skeleton({ children }: { children?: ReactNode }) {
  return (
    <div className="pj-page pj-skeleton" aria-busy aria-label="Loading">
      <div className="pj-section"><i style={{ width: 96, height: 14 }} /><i style={{ width: 120, height: 12 }} /><i style={{ width: '100%', height: 4 }} /></div>
      <div className="pj-section">
        <i style={{ width: 130, height: 14 }} />
        {[0, 1].map((n) => <div key={n} className="pj-skel-row"><i className="tile" /><span><i style={{ width: 140, height: 12 }} /><i style={{ width: 200, height: 10 }} /></span></div>)}
      </div>
      {children}
    </div>
  )
}

export function Bar({ name, line, faces, menu }: { name: string; line: ReactNode; faces: Who[]; menu: () => MenuItem[] }) {
  const [open, setOpen] = useState(false)
  const anchor = useRef<HTMLButtonElement>(null)
  return (
    <header className="pj-bar">
      <div className="pj-bar-text">
        <b>{name}</b>
        <small>
          {faces.length ? <span className="pj-faces">{faces.map((f, i) => <span key={f.name + i}><LiveBot face={f.face} color={f.color} size={16} id={f.name} animated={false} /></span>)}</span> : null}
          {line}
        </small>
      </div>
      <button ref={anchor} className="pj-menu press" aria-label="More" aria-haspopup="menu" onClick={() => setOpen(true)}>
        <Icon name="ellipsis" size={15} />
      </button>
      <AnchoredMenu open={open} onClose={() => setOpen(false)} anchor={anchor} items={menu} />
    </header>
  )
}

/** "Ask about <project>…": a message to the agent the page names, filed in this project. */
function Dock({ project, to, placeholder }: { project: string; to: { store: BotStore; botId: string } | null; placeholder: string }) {
  const app = useApp()
  const [text, setText] = useState('')
  const [busy, setBusy] = useState(false)
  const send = async () => {
    const body = text.trim()
    if (!to || !body || busy) return
    setBusy(true)
    try {
      await to.store.workProjects.send(to.botId, body, project)
      setText('')
      app.select({ computerId: to.store.computer.id, botId: to.botId })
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

/**
 * A project in the main pane. A bound one (a computer's `projectPage` says so) draws the kind's sections; an unbound
 * one, a host without the call, or any error draws the plain topic list, with no banner. Owner only.
 */
export function ProjectView({ project }: { project: ProjectRef }) {
  const app = useApp()
  const stores = app.computers.map((c) => app.store(c.id)).filter((s): s is BotStore => !!s && s.isOwner)
  useModels(stores)
  const { answers, reload } = useProjectAnswers(project.id, stores)
  const [all, setAll] = useState(false)
  const [asksOpen, setAsksOpen] = useState(false)
  const [room, setRoom] = useState<{ item: TopicItem; botId: string } | null>(null)

  const chosen = answers ? choosePage(answers) : null
  const page = chosen?.page ?? null
  const items: TopicItem[] = useMemo(
    () => (chosen ? [chosen.store] : stores).flatMap((store) => store.workProjects.topicsOf(project.id).map((topic) => ({ topic, store }))),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [chosen, project.id, stores.map((s) => s.workProjects.version).join()],
  )
  const who = (agent: string): Who | undefined => {
    const hit = findBot(chosen ? [chosen.store] : stores, agent)
    return hit ? { name: hit.bot.name, ...faceOfBot(hit.bot) } : undefined
  }

  const openTopic = (item: TopicItem) => {
    const botId = [...item.topic.agents].reverse().find((id) => item.store.bots.has(id)) ?? item.topic.agents[0]
    if (botId) setRoom({ item, botId })
  }
  const openChat = (store: BotStore, botId: string) => app.select({ computerId: store.computer.id, botId })

  const onOpen = (t: Target) => {
    if (t.to === 'url' && t.href) window.kith.app.openExternal(t.href)
    else if ((t.to as string) === 'topic' && t.ref) {
      const hit = items.find((i) => i.topic.id === t.ref)
      if (hit) openTopic(hit)
    }
  }
  const host: PageHost = {
    who,
    blockHost: { resolveAgent: (a) => resolver(chosen ? [chosen.store] : stores)(a), onOpen, large: false },
    now: Date.now(),
    openTopic,
    openAsk: (topic) => {
      const store = items.find((i) => i.topic === topic)?.store
      const chat = topic.ask?.chat
      if (store && chat) openChat(store, chat)
    },
    allTopics: () => setAll(true),
    reload,
  }

  const owner = page?.agent ? findBot([chosen!.store], page.agent) : undefined
  const latest = [...items].sort((a, b) => b.topic.updatedAt - a.topic.updatedAt)[0]
  const latestBot = latest && [...latest.topic.agents].reverse().find((id) => latest.store.bots.has(id))
  const to = owner ? { store: owner.store, botId: owner.bot.id } : latest && latestBot ? { store: latest.store, botId: latestBot } : null

  const bound = !!page && !all
  const faces = bound ? barAgents(page, items.map((i) => i.topic)).map(who).filter((w): w is Who => !!w) : []
  // The kind word is Work's until the page answers, so the bar doesn't change under the reader.
  const workKind = stores.flatMap((s) => s.workProjects.sections).find((x) => x.project?.id === project.id && x.kind)?.kind?.title
  const line = bound ? page.kind.title : (workKind ?? topicCount(items.length))
  // Work says the project has a kind but its computer's page didn't come: say so above the plain list.
  const unreachable = answers && !page ? answers.find((a) => a.page === null && a.store.workProjects.sections.some((x) => x.project?.id === project.id && x.kind))?.store : undefined
  const menu = (): MenuItem[] => [
    ...(page && !all ? [{ title: 'All topics', action: () => setAll(true) }] : []),
    ...(owner ? [{ title: `Message ${owner.bot.name}`, action: () => openChat(owner.store, owner.bot.id) }] : []),
    ...(all ? [{ title: `${page?.kind.title ?? 'Project'} page`, action: () => setAll(false) }] : []),
  ]

  let body: ReactNode
  if (!answers) body = <Skeleton><TopicsSection topics={items} host={host} /></Skeleton>
  else if (bound) body = <ProjectPageBody page={page} topics={items} host={host} asksOpen={asksOpen} showAsks={() => setAsksOpen(true)} />
  else body = (
    <div className="pj-page">
      {unreachable ? <p className="pj-error" role="status">{`Couldn't reach ${unreachable.computer.name}.`}</p> : null}
      <TopicList items={items} open={openTopic} />
    </div>
  )

  return (
    <div className="pj-view">
      <Bar name={page?.project.name ?? project.name} line={line} faces={faces} menu={menu} />
      <div className="pj-scroll">{body}</div>
      <Dock project={project.id} to={to} placeholder={`Ask about ${project.name}…`} />
      {room ? (
        <StoreContext.Provider value={room.item.store}>
          <RoomView botId={room.botId} topicId={room.item.topic.id} back={() => setRoom(null)} />
        </StoreContext.Provider>
      ) : null}
    </div>
  )
}
