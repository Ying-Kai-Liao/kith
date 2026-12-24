import { useMemo, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from 'react'
import { asksWaiting } from '@shared/asks'
import { resultList, searchCrew, type CrewHit, type CrewSearchSource } from '@shared/crew-search'
import { goesTo, type GoesToAgent } from '@shared/goes-to'
import { isGroup } from '@shared/models'
import { hasLabel, labelsInUse } from '@shared/room-labels'
import { isTask, taskLastAt, taskTitle } from '@shared/tasks'
import { IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { NewChatButton, SkyPatch } from '../../components/kith'
import { AnchoredMenu, type MenuItem } from '../../components/Overlay'
import { Text } from '../../components/Text'
import { START_CALL_EVENT } from '../../lib/call-event'
import { lastMessageLine } from '../../lib/row-line'
import { callBlockedReason } from '../call/call-availability'
import { useAccount } from '../../store/account'
import { refKey, type BotRef, type Home, type RosterItem } from '../../store/app-model'
import { useApp } from '../../store/context'
import { asksOf } from '../../store/asks-of'
import type { useComputerRoster } from '../../store/computer-roster'
import { BotRoster } from '../BotRoster'
import { useDictation } from '../thread/dictation'
import { UpdateBadge } from '../UpdateButton'
import { HomeRail, HomeRows, useHomeLines } from './HomeRows'
import { SearchResults } from './SearchResults'
import { GoesToPill } from './GoesToPill'
import '../sidebar-footer.css'
import './crew-sidebar.css'

const isMac = window.kith.platform === 'darwin'

/** The sidebar of the main window: Feed and Work above the chats, the search dock, and the narrow rail. */
export function CrewSidebar({ compact, roster, items, listRef, onListKey, onContext, searchRef, newItems, onNewRoom, canCreate, accountOpen, onAccount, onExtensions, filter, emptyNote }: {
  compact: boolean
  roster: ReturnType<typeof useComputerRoster>
  /** Every room shown, for search. */
  items: RosterItem[]
  listRef: RefObject<HTMLDivElement | null>
  onListKey: (e: KeyboardEvent, visible?: BotRef[]) => void
  onContext: Parameters<typeof BotRoster>[0]['onContext']
  /** ⌘F focuses this. */
  searchRef: RefObject<HTMLInputElement | null>
  newItems: () => MenuItem[]
  /** The room list's New room: the group-creation page. */
  onNewRoom: () => void
  canCreate: boolean
  accountOpen: boolean
  onAccount: () => void
  onExtensions: () => void
  /** The computer filter, when there is anything to filter. */
  filter: ReactNode
  emptyNote: ReactNode
}) {
  const app = useApp()
  const [query, setQuery] = useState('')
  const [active, setActive] = useState(0)
  const [newMenu, setNewMenu] = useState(false)
  // The room list's label filter: one label at a time, applied in place to the Crew rows.
  const [label, setLabel] = useState<string | null>(null)
  const newButton = useRef<HTMLDivElement>(null)
  const dictation = useDictation(query, setQuery)
  const searching = query.trim().length > 0

  // The stores change in place and re-render the window on every change, so these are built on each render.
  const stores = roster.sections.map((s) => s.store)
  const lines = useHomeLines(stores, asksWaiting(asksOf(stores)))
  const openHome = (h: Home) => app.openHome(h)

  const byKey = useMemo(() => new Map(items.map((i) => [refKey(i.ref), i])), [items])
  const botOf = (t: BotRef) => byKey.get(refKey(t))?.bot
  const openRef = (ref: BotRef) => {
    if (byKey.has(refKey(ref))) app.select(ref)
  }

  const sources: CrewSearchSource[] = !searching ? [] : items.map((i) => ({
      ref: i.ref,
      name: i.bot.name,
      description: i.bot.description,
      lastMessage: lastMessageLine(i.bot.lastMessage) ?? '',
      isGroup: isGroup(i.bot),
      threads: i.store.allEntries(i.bot.id).filter(isTask).map((t) => ({ id: t.id, title: taskTitle(t), at: taskLastAt(t) })),
  }))
  const results = searching ? searchCrew(sources, query) : null
  const hits = results ? resultList(results) : []

  const openHit = (hit: CrewHit | undefined) => {
    if (!hit) return
    dictation.stop()
    openRef(hit.ref)
    if (hit.entryId) byKey.get(refKey(hit.ref))?.store.requestThread(hit.ref.botId, hit.entryId)
    change('')
  }
  const onSearchKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.nativeEvent.isComposing) return
    const digit = Number(e.key)
    if ((isMac ? e.metaKey : e.ctrlKey) && digit >= 1 && digit <= 9) {
      e.preventDefault()
      openHit(hits[digit - 1])
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      const step = e.key === 'ArrowDown' ? 1 : -1
      setActive((i) => (hits.length ? (i + step + hits.length) % hits.length : 0))
    } else if (e.key === 'Enter') {
      e.preventDefault()
      // Search never sends a miss. Sending requires the arrow or an explicit shortcut.
      if (isMac ? e.metaKey : e.ctrlKey) sendNew()
      else openHit(hits[active] ?? hits[0])
    } else if (e.key === 'Escape') {
      dictation.stop()
      change('')
    }
  }
  const change = (text: string) => {
    setQuery(text)
    setActive(0)
    if (!text.trim()) setPick(null)
  }

  // Stage attachments in the named destination, never an unrelated chat on a search miss.
  const attach = async () => {
    const target = attachTarget
    if (!target) return
    const picked = await window.kith.app.pickFiles()
    if (!picked.length) return
    target.store.stageFiles(target.bot.id, picked)
    dictation.stop()
    openRef(target.ref)
    change('')
  }

  // "Goes to": the owner's own agents only (no groups, no outside bots). The user's tap in the pill holds until the
  // box is cleared.
  const [pick, setPick] = useState<string | null>(null)
  const sending = useRef(false)
  const selectedKey = app.selection ? refKey(app.selection) : null
  const agents: GoesToAgent[] = items
    .filter((i) => !isGroup(i.bot) && !i.bot.botGuest)
    .map((i) => ({ key: refKey(i.ref), name: i.bot.name, lastAt: i.bot.lastAt, selected: refKey(i.ref) === selectedKey }))
  const route = goesTo(agents, query, pick)
  const candidate = searching
    ? (route.target ? byKey.get(route.target.key) : undefined)
    : (app.selection ? byKey.get(refKey(app.selection)) : undefined) ?? items[0]
  const attachTarget = candidate?.bot.botGuest ? undefined : candidate
  // A message needs words; an unknown @name is not sent anywhere (it would otherwise go to the wrong agent).
  const canSend = !!route.target && !!route.text
  const sendNew = () => {
    const to = route.target && byKey.get(route.target.key)
    if (!to || !route.text || sending.current) return
    sending.current = true
    dictation.stop()
    to.store.send(route.text, to.bot.id, null, [], undefined, [], true)
    openRef(to.ref)
    change('')
    sending.current = false
  }

  const labels = labelsInUse(items.map((i) => i.bot))
  // A label nobody uses any more (its last room was relabelled or deleted) no longer filters.
  const activeLabel = label && labels.includes(label) ? label : null
  const shownRoster = activeLabel
    ? { ...roster, sections: roster.sections.map((s) => ({ ...s, items: s.items.filter((i) => hasLabel(i.bot, activeLabel)) })) }
    : roster

  const profile = <SidebarProfile accountOpen={accountOpen} onAccount={onAccount} />
  const newMenuNode = <AnchoredMenu open={newMenu} onClose={() => setNewMenu(false)} anchor={newButton} items={newItems} />

  if (compact) {
    return (
      <>
        <div className="cs-rail-top drag">
          <div className="no-drag cs-rail-stack">
            {profile}
            <div ref={newButton}>
              {canCreate ? <NewChatButton onClick={() => setNewMenu(true)} /> : null}
            </div>
            <HomeRail asks={lines.asks} home={app.home} open={openHome} />
          </div>
          {newMenuNode}
        </div>
        <div className="roster" ref={listRef} tabIndex={0} onKeyDown={onListKey}>
          <BotRoster roster={roster} compact onContext={onContext} />
        </div>
        <div className="cs-rail-foot">
          {filter}
          <IconButton title="Extensions" icon="square.grid.2x2" size={36} onClick={onExtensions} />
          <UpdateBadge size={32} />
        </div>
      </>
    )
  }

  const hint = route.how === 'unknown'
    ? 'Check the agent name after @.'
    : route.how === 'none' ? 'Try another name or thread title.'
    : !route.text ? 'Type a message after the agent name.'
    : `Use the send arrow or ${isMac ? '⌘ Return' : 'Ctrl+Enter'} to start a new session.`
  const body = searching && results ? (
    <SearchResults hint={hint} results={results} query={query} active={active} bots={(hit) => botOf(hit.ref)} onActive={setActive} open={openHit} />
  ) : (
    <>
      <HomeRows lines={lines} home={app.home} open={openHome} />
      {filter ? <div className="cs-filter no-drag">{filter}</div> : null}
      <div className="cs-labels no-drag" role="group" aria-label="Room labels">
        {labels.map((l) => (
          <button key={l} className={`cs-label press ${l === activeLabel ? 'on' : ''}`} aria-pressed={l === activeLabel} onClick={() => setLabel(l === activeLabel ? null : l)}>
            {l}
          </button>
        ))}
        {canCreate ? (
          <button className="cs-label cs-new-room press" onClick={onNewRoom}>
            <Icon name="plus" size={11} weight="medium" /> New room
          </button>
        ) : null}
      </div>
      <BotRoster roster={shownRoster} compact={false} onContext={onContext} />
      {emptyNote}
    </>
  )
  const callShown = !searching && !!app.selection
  // Blocked calls say why instead of doing nothing (the chat's own phone button does the same).
  const callBlocked = callShown && app.selection ? (() => { const item = byKey.get(refKey(app.selection!)); return item ? callBlockedReason(item.store) : null })() : null
  return (
    <>
      <div className="cs-top drag">
        <div className="cs-top-inner no-drag">
          {profile}
          <div ref={newButton}>
            {canCreate ? <NewChatButton onClick={() => setNewMenu(true)} /> : null}
          </div>
        </div>
        {newMenuNode}
      </div>
      <div className="roster" ref={listRef} tabIndex={0} onKeyDown={searching ? undefined : (e) => onListKey(e, activeLabel ? roster.navigable.filter((i) => hasLabel(i.bot, activeLabel)).map((i) => i.ref) : undefined)}>
        {body}
      </div>
      <div className="cs-dock">
        {searching ? <GoesToPill route={route} onPick={setPick} /> : null}
        <div className={`cs-box kith-glass ${searching ? 'typing' : ''}`}>
          <button className="cs-box-plus" aria-label="Attach files or images" title={attachTarget ? `Attach files in ${attachTarget.bot.name}` : 'Choose an agent first'} disabled={!attachTarget} onClick={() => void attach()}>
            <Icon name="plus" size={15} weight="medium" />
          </button>
          <input
            ref={searchRef}
            className="cs-box-field"
            value={query}
            placeholder="Find or ask…"
            aria-label="Find a room, agent or thread"
            spellCheck={false}
            readOnly={dictation.listening}
            onChange={(e) => change(e.target.value)}
            onKeyDown={onSearchKey}
          />
          {/* While recording: Stop (the words stay to edit) and, once something is heard, open the top match. */}
          {dictation.listening ? (
            <button className="cs-box-mic on" aria-label="Stop recording" title="Stop recording: edit before opening" onClick={() => { dictation.stop(); searchRef.current?.focus() }}>
              <Icon name="stop.fill" size={11} weight="medium" />
            </button>
          ) : null}
          {query && !dictation.listening ? (
            <button className="cs-box-mic" aria-label="Clear search" title="Clear search (Esc)" onClick={() => { change(''); searchRef.current?.focus() }}>
              <Icon name="xmark" size={11} weight="bold" />
            </button>
          ) : null}
          {searching ? (
            <button className="cs-box-send" aria-label={route.target ? `Send to ${route.target.name} as a new session` : 'Send'} title={`Send as a new session (${isMac ? '⌘ Return' : 'Ctrl+Enter'})`} disabled={!canSend} onClick={sendNew}>
              <Icon name="arrow.up" size={13} weight="bold" />
            </button>
          ) : !dictation.listening && window.kith.speech.available ? (
            <button className="cs-box-mic" aria-label="Dictate" onClick={dictation.start}>
              <Icon name="mic" size={15} weight="medium" />
            </button>
          ) : null}
        </div>
        <div className={`cs-call-slot ${callShown ? 'shown' : ''}`} aria-hidden={!callShown} inert={!callShown}>
          <button className="cs-call kith-glass" aria-label={callBlocked ?? 'Call'} title={callBlocked ?? 'Call'} disabled={!!callBlocked} tabIndex={callShown ? 0 : -1} onClick={() => window.dispatchEvent(new Event(START_CALL_EVENT))}>
            <Icon name="phone.fill" size={16} />
          </button>
        </div>
      </div>
    </>
  )
}

/** The profile picture: the account's photo, else a piece of sky (you are always dawn). */
function SidebarProfile({ accountOpen, onAccount }: { accountOpen: boolean; onAccount: () => void }) {
  const { user } = useAccount()
  return (
    <button className={`cs-profile ${accountOpen ? 'open' : ''}`} aria-label="Open account menu for Account" aria-expanded={accountOpen} title="Account" onClick={onAccount}>
      {user?.avatarURL ? <img className="cs-profile-photo" src={user.avatarURL} alt="" /> : <SkyPatch id={user?.userId ?? 'you'} you size={30} />}
    </button>
  )
}

/** Shown in the list when nothing is: no bots yet, or no computer. */
export function RosterEmpty({ online }: { online: boolean }) {
  return (
    <div className="roster-empty">
      <Text as="div" size="body" weight="medium">{online ? 'No agents yet' : 'Waiting for a computer'}</Text>
      {online ? <Text as="div" size="callout" tone="secondary">Choose New chat, then New agent.</Text> : null}
    </div>
  )
}
