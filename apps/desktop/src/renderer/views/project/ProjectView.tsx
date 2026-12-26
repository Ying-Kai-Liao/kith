import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import type { Target } from '../../../shared/blocks-contract.gen.ts'
import type { MenuItem } from '../../components/Overlay'
import { useModels } from '../../lib/observable'
import type { ProjectRef } from '../../store/app-model'
import { StoreContext, useApp } from '../../store/context'
import type { BotStore } from '../../store/bot-store'
import { clearWantedFiles, filesWanted } from '../../store/project-files'
import { RoomView } from '../thread/RoomView'
import { arrowNav, SkeletonRows, useLate } from '../work/Row'
import { faceOfBot, findBot, resolver } from './agents'
import { mergeFiles } from './files'
import { AllFiles, FilesSection, type PageFiles } from './FilesSection'
import { Bar, Dock } from './Frame'
import { barAgents, choosePage, topicCount, type Page } from './model'
import { ProjectPageBody, TopicsSection, type PageHost, type Who } from './ProjectPage'
import { TopicList, type TopicItem } from './TopicList'
import { useFilesHost } from './useFilesHost'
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

/**
 * The project's files from every owner computer, read on arrival, again on focus and on "Try again". Only where they
 * can be opened (the Mac app). The last read is kept, so a return shows it at once.
 */
function useProjectFiles(project: string, stores: BotStore[]): { state: PageFiles; reload: () => void } {
  const key = stores.map((s) => s.computer.id).join()
  const known = window.kith.projectFiles ? stores : []
  const read = () => known.forEach((s) => void s.projectFiles.loadProject(project))
  useEffect(() => {
    read()
    window.addEventListener('focus', read)
    return () => window.removeEventListener('focus', read)
  }, [project, key]) // eslint-disable-line react-hooks/exhaustive-deps
  const merged = mergeFiles(
    known.flatMap((s) => {
      const kept = s.projectFiles.full.get(project)
      return kept ? [{ computerId: s.computer.id, files: kept.files, total: kept.total }] : []
    }),
  )
  const down = known.filter((s) => s.projectFiles.fullFailed.has(project))
  const failed = down.length > 0
  const kept = down.flatMap((s) => s.projectFiles.full.get(project) ?? [])
  const partial = kept.length < down.length
  const asOf = kept.length ? Math.min(...kept.map((k) => k.readAt)) : null
  const loading = known.some((s) => !s.projectFiles.full.has(project) && !s.projectFiles.fullFailed.has(project))
  return { state: { ...merged, loading, failed, asOf, partial }, reload: read }
}

/** While the page is read: shapes over the Topics section, which is already known. They hold their place from the start, so nothing jumps when they show. */
function Skeleton({ children }: { children?: ReactNode }) {
  const late = useLate(true)
  return (
    <div className="pj-page">
      <div className={late ? 'pj-skeleton' : 'pj-skeleton waiting'} aria-busy aria-label="Loading">
        <i className="wk-skel wk-skel-title" style={{ width: 96 }} />
        <SkeletonRows n={2} />
      </div>
      {children}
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
  const [allFiles, setAllFiles] = useState(false)
  const files = useProjectFiles(project.id, stores)
  const filesHost = useFilesHost(stores)
  const scroll = useRef<HTMLDivElement>(null)
  // Where the page was when "All files" opened, so Back returns to it.
  const left = useRef(0)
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

  // Work's files line opens this page at Files: once the page above it has its height.
  useEffect(() => {
    if (!answers || !filesWanted(project.id)) return
    const box = scroll.current
    const section = box?.querySelector<HTMLElement>('.pj-files')
    if (box && section) box.scrollTop += section.getBoundingClientRect().top - box.getBoundingClientRect().top - 12
    if (!files.state.loading) clearWantedFiles()
  })
  useLayoutEffect(() => {
    if (scroll.current) scroll.current.scrollTop = allFiles ? 0 : left.current
  }, [allFiles])
  const openAllFiles = () => {
    left.current = scroll.current?.scrollTop ?? 0
    setAllFiles(true)
  }
  const filesSection = <FilesSection project={project.id} state={files.state} host={filesHost} now={Date.now()} onAll={openAllFiles} onRetry={files.reload} />

  const bound = !!page && !all && !allFiles
  const faces = bound ? barAgents(page, items.map((i) => i.topic)).map(who).filter((w): w is Who => !!w) : []
  // The kind word is Work's until the page answers, so the bar doesn't change under the reader.
  const workKind = stores.flatMap((s) => s.workProjects.sections).find((x) => x.project?.id === project.id && x.kind)?.kind?.title
  const line = bound ? page.kind.title : (workKind ?? topicCount(items.length))
  // Work says the project has a kind but its computer's page didn't come: say so above the plain list.
  const unreachable = answers && !page ? answers.find((a) => a.page === null && a.store.workProjects.sections.some((x) => x.project?.id === project.id && x.kind))?.store : undefined
  const menu = (): MenuItem[] => allFiles ? [{ title: 'Project page', action: () => setAllFiles(false) }] : [
    ...(page && !all ? [{ title: 'All topics', action: () => setAll(true) }] : []),
    ...(owner ? [{ title: `Message ${owner.bot.name}`, action: () => openChat(owner.store, owner.bot.id) }] : []),
    ...(all ? [{ title: `${page?.kind.title ?? 'Project'} page`, action: () => setAll(false) }] : []),
  ]

  let body: ReactNode
  if (allFiles) body = <div className="pj-page"><AllFiles project={project.id} files={files.state.files} host={filesHost} now={Date.now()} /></div>
  else if (!answers) body = <Skeleton><TopicsSection topics={items} host={host} />{filesSection}</Skeleton>
  else if (bound) body = <ProjectPageBody page={page} topics={items} host={host} asksOpen={asksOpen} showAsks={() => setAsksOpen(true)} files={filesSection} />
  else body = (
    <div className="pj-page">
      {unreachable ? <p className="pj-error" role="status">{`Couldn't reach ${unreachable.computer.name}.`}</p> : null}
      <TopicList items={items} open={openTopic} />
      {all && page ? null : filesSection}
    </div>
  )

  return (
    <div className="pj-view">
      <Bar name={page?.project.name ?? project.name} line={allFiles ? 'All files' : line} faces={faces} menu={menu} onBack={allFiles ? () => setAllFiles(false) : all && page ? () => setAll(false) : () => app.openHome('work')} />
      <div ref={scroll} className="pj-scroll" onKeyDown={arrowNav}>{body}</div>
      <Dock project={project.id} to={to} placeholder={`Ask about ${project.name}…`} onSent={(store, botId) => app.select({ computerId: store.computer.id, botId })} />
      {room ? (
        <StoreContext.Provider value={room.item.store}>
          <RoomView botId={room.botId} topicId={room.item.topic.id} back={() => setRoom(null)} />
        </StoreContext.Provider>
      ) : null}
    </div>
  )
}
