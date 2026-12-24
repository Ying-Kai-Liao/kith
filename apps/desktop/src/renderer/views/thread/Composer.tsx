import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type ReactNode } from 'react'
import { isGroup, isWorkingIn, normalizeBot, type Bot } from '@shared/models'
import type { BotStore } from '../../store/bot-store'
import { defaultFolderOf } from '@shared/place-folders'
import { ownTurnRunning, roomAgentNames } from '@shared/room-people'
import { currentTask, sendInTask } from '@shared/tasks'
import { threadWriterMessage } from '@shared/thread-writer'
import { useDimmedAgents } from './room-facts'
import { BotAvatar } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import { DropdownMenu } from '../../components/Controls'
import { ChatIntro, isStarter } from './ChatIntro'
import type { FreshDestination } from './FreshChat'
import { correctionTarget, instructions, intentText, type Intent } from './chat-intent'
import { usePresence } from '../../components/Overlay'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import { useStore } from '../../store/context'
import { MAX_FILE_SIZE, type OutgoingFile } from '../../store/bot-store'
import { StartingFolderChip, type StartingPick } from '../bots/PlaceFolderPicker'
import { pluginsFor } from '../marketplace/plugins'
import { quotesOf, withQuote } from './reply-quote'
import { targetsOf, useDestination } from './task-target'
import { composerEnter } from './composer-keyboard'
import { CommandMenu, useCommandMenu } from './CommandMenu'
import { TurnsChip, TurnsPopover } from './ConversationLine'
import { clampTurns, DEFAULT_TURNS } from '@shared/conversation'
import { ComposerAttachment } from './ComposerAttachment'
import { useDictation } from './dictation'
import { slashCommands, slashQuery, type SlashCommand } from './slash-commands'

type Trailing = 'interrupt' | 'stop' | 'call' | 'send'

/**
 * The message box under a chat: send, or stop while the bot (or the group) is
 * working there. In a group, typing `@` suggests its bots; with one bot, a leading `/` lists its commands.
 */
export function Composer({ botId, onCall, onInterrupt, liveLine = false, fresh }: {
  fresh?: FreshDestination
  botId: string
  /** The room's live line is up above the box and carries Stop, so the box's own doesn't. */
  liveLine?: boolean
  /** Starts a voice call; while the box is empty it takes the send button's place. */
  onCall?: (() => void) | null
  /** Interrupts the bot while it is speaking in a voice call. */
  onInterrupt?: (() => void) | null
}) {
  const store = useStore()
  // Remount transient editor state (selection, attachments, IME) when its destination changes.
  return <DestinationComposer key={JSON.stringify([store.contextId, store.computer.id, botId])}
    botId={botId} fresh={fresh} onCall={onCall} onInterrupt={onInterrupt} liveLine={liveLine} />
}

/** A group's bots, or for an invited person's room the agents it names (they have no bots of their own to mention). */
function roomMembers(store: BotStore, bot: Bot): Bot[] {
  const room = store.myRooms.get(bot.id)
  return room ? roomAgentNames(room).map((name) => normalizeBot({ id: `room-agent:${name}`, name })) : store.members(bot)
}

function DestinationComposer({ botId, onCall, onInterrupt, liveLine, fresh }: {
  fresh?: FreshDestination
  botId: string; onCall?: (() => void) | null; onInterrupt?: (() => void) | null; liveLine: boolean
}) {
  const store = useStore()
  const plugins = useModel(pluginsFor(store))
  const bot = store.bots.get(botId) ?? null
  const drafts = store.composerDrafts
  const draftKey = fresh ? 'new-chat' : null
  const draft = useSyncExternalStore(drafts.subscribe, () => drafts.get(botId, draftKey))
  const setDraft = (text: string) => drafts.set(botId, draftKey, text)
  const intentKey = fresh ? 'new-chat-intent' : 'chat-intent'
  const savedIntent = useSyncExternalStore(drafts.subscribe, () => drafts.get(botId, intentKey))
  const intent = savedIntent === 'Plan' || savedIntent === 'Team' ? savedIntent : 'Ask'
  const setIntent = (mode: Intent) => drafts.set(botId, intentKey, mode === 'Ask' ? '' : mode)
  const [files, setFiles] = useState<OutgoingFile[]>([])
  const appendRef = useRef<(incoming: { name: string; data: Uint8Array }[]) => void>(() => {})
  const dictation = useDictation(draft, setDraft)
  const field = useRef<HTMLTextAreaElement>(null)
  const measure = useRef<HTMLDivElement>(null)
  const composing = useRef(false)
  /** Text pasted into this draft since the last send. */
  const pasted = useRef<string[]>([])
  // The chat's one box sends into a task: the one a card's Reply picked, else the newest while it goes on (as the host
  // would route it); with no task going on, the message starts one. v52 has no "Continues" pill or "New task" button.
  const tasks = !!bot && bot.tasks
  const targets = targetsOf(store)
  const destination = useDestination(store, botId)
  const { going, picked } = destination
  const newTask = !!fresh || destination.newTask
  const goesOn = newTask ? null : going
  const startsNew = tasks && newTask
  const place = tasks ? goesOn?.id ?? currentTask(store.chat(botId))?.id ?? null : null
  const [taking, setTaking] = useState(false)
  // "Reply" on a message: its first line, quoted over the box and in front of what is sent.
  const quotes = quotesOf(store)
  useSyncExternalStore(quotes.subscribe, quotes.getVersion)
  const quote = fresh ? null : quotes.get(botId)
  // The folder the next new task starts in; the chat's own shows until one is picked.
  const [taskFolder, setTaskFolder] = useState<StartingPick | null>(null)
  // A task's Stop is on its card; a turn in the chat's own lane has no card, so its Stop stays here.
  const working = !!bot && (isWorkingIn(bot, botId, place) || isWorkingIn(bot, botId, null)) && !startsNew && !liveLine
  // A seated person's room has no run of its own to read: their Stop shows while a turn their message started goes on
  // (read from the room's lines; the host ends only their own turns).
  const memberRoom = store.myRooms.get(botId)
  const ownRunning = !!memberRoom && !liveLine && ownTurnRunning(store.allEntries(botId), roomAgentNames(memberRoom), Date.now())
  const stopHere = (working && (!tasks || isWorkingIn(bot, botId, null))) || ownRunning
  // In a group, how many turns this message gives the room; it starts at 10 for every message.
  const inGroup = !!bot && isGroup(bot)
  const [turns, setTurns] = useState(DEFAULT_TURNS)
  const [turnsOpen, setTurnsOpen] = useState(false)
  const empty = !draft.trim() && !files.length
  const canSend = !empty && (intent === 'Ask' || !!draft.trim()) && !taking && (store.connection.kind === 'online' || (store.canQueue && !files.length))
  const canAttach = !!bot
  const followUp = working && !inGroup && store.isOwner && !!bot && !bot.botGuest && store.connection.kind === 'online'
  const steerId = followUp && bot.status === 'working' && isWorkingIn(bot, botId, goesOn?.id ?? null)
    ? correctionTarget(store.allEntries(botId), goesOn?.id ?? null) : null
  const canChooseIntent = !inGroup && !store.myRooms.has(botId)

  const placeholder = fresh ? `Message ${bot?.name ?? 'agent'}…` : store.myRooms.has(botId) ? 'Message, or @ an agent' : bot && isGroup(bot) ? 'Message everyone · @ to ask one bot' : startsNew ? `Tell ${bot?.name ?? ''}…` : working ? `Queue a message for ${bot?.name ?? ''}` : `Tell ${bot?.name ?? ''}…`

  // A routine's "Try it" fills the box.
  const routineDraft = fresh ? undefined : store.routineDrafts.get(botId)
  useEffect(() => {
    if (routineDraft === undefined) return
    const incoming = store.consumeRoutineDraft(botId)
    if (incoming === undefined) return
    const previous = drafts.get(botId, null)
    drafts.set(botId, null, previous ? `${previous}\n${incoming}` : incoming)
    field.current?.focus()
  }, [routineDraft, botId, store, drafts])

  // Files picked in the sidebar's dock arrive here once their chat is open.
  const staged = fresh ? undefined : store.stagedFiles.get(botId)
  useEffect(() => {
    if (!staged) return
    const incoming = store.takeStagedFiles(botId)
    if (incoming) appendRef.current(incoming)
    field.current?.focus()
  }, [staged, botId, store])

  // Measure a separate, wrapping copy: collapsing the live textarea to zero breaks its
  // height transition, caret scroll and IME composition. Observe font/width changes too.
  useLayoutEffect(() => {
    const el = field.current
    const mirror = measure.current
    if (!el || !mirror) return
    const resize = () => {
      const style = getComputedStyle(el)
      const line = parseFloat(style.lineHeight)
      const padding = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom)
      const height = Math.min(mirror.getBoundingClientRect().height, line * 8 + padding)
      el.style.height = `${height}px`
    }
    resize()
    const observer = new ResizeObserver(resize)
    observer.observe(mirror)
    return () => observer.disconnect()
  }, [])

  const mentionQuery = (() => {
    if (!bot || !isGroup(bot)) return null
    const at = draft.lastIndexOf('@')
    if (at < 0) return null
    if (at > 0 && !/\s/.test(draft[at - 1]!)) return null
    const query = draft.slice(at + 1)
    return /\n/.test(query) || query.length > 24 ? null : query
  })()
  const dimmed = useDimmedAgents(botId)
  const suggestions: Bot[] =
    mentionQuery !== null && bot ? roomMembers(store, bot).filter((m) => !mentionQuery || m.name.toLowerCase().includes(mentionQuery.toLowerCase())) : []

  const mention = (member: Bot) => {
    const at = draft.lastIndexOf('@')
    if (at < 0) return
    setDraft(`${draft.slice(0, at)}@${member.name} `)
    field.current?.focus()
  }

  // Not in a group: each member has its own skills.
  const skillsShown = !!bot && !isGroup(bot)
  const slash = slashQuery(draft)
  const commands = slash === null ? [] : slashCommands(bot, slash, skillsShown ? plugins.installedSkills : [])

  const run = (command: SlashCommand) => {
    if (!bot) return
    switch (command.action.kind) {
      case 'skill':
        setDraft(`/${command.action.id} `)
        break
    }
    field.current?.focus()
  }
  const menu = useCommandMenu(draft, commands, run)

  const append = (incoming: { name: string; data: Uint8Array }[]) => {
    if (!canAttach) return
    const accepted: OutgoingFile[] = []
    for (const f of incoming) {
      if (f.data.length > MAX_FILE_SIZE) {
        store.setError(`${f.name} is larger than 100 MB.`)
        continue
      }
      accepted.push({ id: crypto.randomUUID(), name: f.name, data: f.data })
    }
    setFiles((list) => [...list, ...accepted])
  }

  appendRef.current = append

  const submit = (steer = false) => {
    // Send while recording: the recording ends and what it heard goes with the message.
    if (dictation.listening) dictation.stop()
    if (!canSend) return
    const into = goesOn
    const replyRoot = targets.get(botId)
    const memberThread = memberRoom && typeof replyRoot === 'string' && replyRoot !== 'new' ? replyRoot : null
    const text = intentText(intent, withQuote(draft, quote))
    const delivery = followUp ? (steer && steerId ? { steerEntryId: steerId } : { queueOnly: true as const }) : undefined
    const send = () => store.send(text, botId, into?.id ?? memberThread,  files, undefined, pasted.current, startsNew, startsNew ? (taskFolder?.start ?? null) : null, null, inGroup ? clampTurns(turns) : null, null, delivery)
    // A picked task an idle terminal holds is taken over first; if that fails the text stays here, never sent as a new task.
    setTaking(true)
    void sendInTask(into?.data.thread, picked, () => store.ready().then((c) => c.takeOverThread(botId, into!.id)), send).then((failure) => {
      setTaking(false)
      if (failure === null) {
        clear()
        fresh?.sent()
        return
      }
      store.setError(`Couldn't take over from the terminal, so nothing was sent (${threadWriterMessage(failure)}). Your message is still in the box.`)
    })
  }

  const clear = () => {
    setTurns(DEFAULT_TURNS)
    setTurnsOpen(false)
    pasted.current = []
    setIntent('Ask')
    if (!fresh) quotes.set(botId, null)
    if (!fresh && (newTask || memberRoom)) targets.set(botId, null)
    setTaskFolder(null)
    setDraft('')
    setFiles([])
    field.current?.focus()
  }

  // While recording, the mic is its Stop and this is its Send.
  const trailing: Trailing = dictation.listening ? 'send' : onInterrupt && !draft && !files.length ? 'interrupt' : stopHere && !draft && !files.length ? 'stop' : onCall && !draft && !files.length ? 'call' : 'send'
  const [symbol, label] = ({
    interrupt: ['stop.fill', 'Interrupt'],
    stop: ['stop.fill', 'Stop'],
    call: ['waveform', 'Call'],
    send: ['arrow.up', followUp ? 'Queue' : 'Send'],
  } as const)[trailing]
  const enabled = trailing !== 'send' || canSend

  return (
    <>
      {fresh && bot && <ChatIntro bot={bot} onStart={(mode, text) => {
        setIntent(mode)
        if (!draft.trim() || isStarter(draft)) setDraft(text)
        field.current?.focus()
      }} />}
      <VStack>
        <ComposerReveal open={suggestions.length > 0}>
          <div className="mentions">
            {suggestions.map((m) => (
              <button key={m.id} className={`press mention ${m.hqAgent && dimmed.has(m.hqAgent) ? 'dimmed' : ''}`} onClick={() => mention(m)}>
                <BotAvatar bot={m} size={18} animated={false} />
                <Text size="subheadline" tone="text">{m.name}</Text>
                {m.hqAgent && dimmed.has(m.hqAgent) ? <Text size="footnote" tone="secondary">won't answer here</Text> : null}
              </button>
            ))}
          </div>
        </ComposerReveal>
        <div
          className="composer"
          onDragOver={(e) => {
            if (canAttach && e.dataTransfer.types.includes('Files')) e.preventDefault()
          }}
          onDrop={(e) => {
            if (!canAttach) return
            e.preventDefault()
            void Promise.all([...e.dataTransfer.files].map(async (f) => ({ name: f.name, data: new Uint8Array(await f.arrayBuffer()) }))).then(append)
          }}
        >
          <div className="composer-surface">
            {intent !== 'Ask' && <div className="intent-preview" role="status">
              <span>{instructions[intent]}</span>
              <button aria-label="Remove instruction" onClick={() => setIntent('Ask')}><Icon name="xmark" size={11} /></button>
            </div>}
            {inGroup && !empty && turnsOpen ? <TurnsPopover turns={turns} setTurns={setTurns} close={() => { setTurnsOpen(false); field.current?.focus() }} /> : null}
            <CommandMenu commands={menu.shown} index={menu.index} hover={menu.hover} pick={run} />
            <ComposerReveal open={!!quote}>
              <div className="reply-chip">
                <Icon name="arrowshape.turn.up.left" size={11} color="var(--secondary)" />
                <Text size="footnote" tone="secondary" truncate>{quote ?? ''}</Text>
                <button className="press reply-chip-x" title="Don't reply to this" aria-label="Remove the quoted message" onClick={() => { quotes.set(botId, null); if (memberRoom) targets.set(botId, null); field.current?.focus() }}>
                  <Icon name="xmark" size={9} weight="semibold" />
                </button>
              </div>
            </ComposerReveal>
            <ComposerReveal open={startsNew && !!bot && !!bot.folder && !isGroup(bot)}>
              <div className="place-chip-row composer-folder">
                <StartingFolderChip inherited={bot ? defaultFolderOf(bot) : null} value={taskFolder} onChange={setTaskFolder} />
              </div>
            </ComposerReveal>
            <ComposerReveal open={files.length > 0}>
              <div className="file-chips">
                {files.map((f) => (
                  <ComposerAttachment key={f.id} file={f} remove={() => setFiles((list) => list.filter((x) => x.id !== f.id))} />
                ))}
              </div>
            </ComposerReveal>
            <div className="composer-box">
              <div className="composer-field">
                <div ref={measure} className="composer-measure" aria-hidden="true">{draft + '\u200b'}</div>
                <textarea
                  ref={field}
                  autoFocus={!!fresh}
                  rows={1}
                  value={draft}
                  readOnly={dictation.listening}
                  placeholder={placeholder}
                  spellCheck
                  aria-label="Message"
                  aria-keyshortcuts="Enter Shift+Enter"
                  onCompositionStart={() => { composing.current = true }}
                  onCompositionEnd={() => { composing.current = false }}
                  onChange={(e) => {
                    setDraft(e.target.value)
                    // Starting a command: list the computer's skills again.
                    if (skillsShown && e.target.value === '/') void plugins.refresh()
                  }}
                  onKeyDown={(e) => {
                    // With the turns popover open, Up and Down step the number; Return still sends.
                    if (turnsOpen && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) {
                      e.preventDefault()
                      setTurns((n) => clampTurns(n + (e.key === 'ArrowUp' ? 1 : -1)))
                      return
                    }
                    if (menu.onKey(e, composing.current || e.nativeEvent.isComposing || e.keyCode === 229)) return
                    // Return sends, Shift-Return adds a line; an input method's Return picks its candidate.
                    const action = composerEnter({ key: e.key, shiftKey: e.shiftKey, altKey: e.altKey, repeat: e.repeat, isComposing: composing.current || e.nativeEvent.isComposing, keyCode: e.keyCode })
                    if (e.key === 'Enter' && e.repeat && !e.shiftKey && !e.altKey) e.preventDefault()
                    if (action === 'send') {
                      e.preventDefault()
                      submit()
                    }
                  }}
                  onPaste={(e) => {
                    if (dictation.listening) return
                    const types = [...e.clipboardData.types]
                    const hasFiles = types.includes('Files')
                    // Pasted text is sent marked as pasted: memory never takes it as the user's own words.
                    if (types.includes('text/plain') && !e.clipboardData.files.length) pasted.current.push(e.clipboardData.getData('text/plain'))
                    // ⌘V with a copied file or image: attach it (the field alone would paste a name).
                    if (!canAttach) return
                    if (!hasFiles || (types.includes('text/plain') && !e.clipboardData.files.length)) return
                    e.preventDefault()
                    void window.kith.app.readClipboardFiles().then((picked) => {
                      if (picked.length) return append(picked)
                      return Promise.all([...e.clipboardData.files].map(async (f) => ({ name: f.name || `pasted-${Date.now()}.png`, data: new Uint8Array(await f.arrayBuffer()) }))).then(append)
                    })
                  }}
                />
              </div>
              <div className="composer-tools">
                {canAttach ? (
                  <button className="press composer-add" aria-label="Add files" title="Add files" onClick={() => void window.kith.app.pickFiles().then(append)}>
                    <Icon name="plus" size={13} weight="medium" color="var(--text)" />
                  </button>
                ) : null}
                {fresh && bot && !files.length && !dictation.listening ? (
                  <DropdownMenu title="Choose agent" className="chat-choice" items={() => fresh.agents.map((agent) => ({
                    title: agent.name, selected: bot.id === agent.id, leading: <BotAvatar bot={agent} size={20} animated={false} />,
                    action: () => fresh.pick(agent.id),
                  }))}>
                    <span>@ {bot.name}</span><Icon name="chevron.down" size={9} />
                  </DropdownMenu>
                ) : null}
                {canChooseIntent ? (
                  <DropdownMenu title="Message style" className="chat-choice intent-choice" items={() => (['Ask', 'Plan', 'Team'] as const).map((mode) => ({
                    title: mode, selected: mode === intent,
                    detail: { Ask: 'Send as written', Plan: 'Request a plan before action', Team: 'Request a team proposal' }[mode],
                    action: () => { setIntent(mode); field.current?.focus() },
                  }))}>
                    {intent}<Icon name="chevron.down" size={9} />
                  </DropdownMenu>
                ) : <button className="chat-choice" title="Mention a member" onClick={() => {
                  setDraft(draft + (draft && !/\s$/.test(draft) ? ' @' : '@'))
                  field.current?.focus()
                }}>@</button>}
                <span className="chat-tool-space" />
                {dictation.available ? (
                  <button
                    className={`press composer-mic ${dictation.listening ? 'on' : ''}`}
                    aria-label={dictation.listening ? 'Stop recording' : 'Dictate'}
                    title={dictation.listening ? 'Stop recording: edit before sending' : 'Dictate'}
                    onClick={() => {
                      if (!dictation.listening) return dictation.start()
                      dictation.stop()
                      field.current?.focus()
                    }}
                  >
                    <Icon name={dictation.listening ? 'stop.fill' : 'mic'} size={dictation.listening ? 11 : 13} weight="medium" />
                  </button>
                ) : null}
                {inGroup && !empty ? <TurnsChip turns={turns} open={turnsOpen} toggle={() => setTurnsOpen((o) => !o)} /> : null}
                {steerId && !empty && <button className="chat-choice steer" disabled={!canSend}
                  title="Restart the current request with this correction. If it has finished, send as a follow-up."
                  onClick={() => submit(true)}>Steer</button>}
                <button
                  className={trailing === 'interrupt' ? 'press composer-send interrupt' : followUp && trailing === 'send' ? 'press composer-send queue-send' : 'press composer-send'}
                  disabled={!enabled}
                  aria-label={label}
                  title={label}
                  onClick={() => {
                    if (trailing === 'interrupt') onInterrupt?.()
                    else if (trailing === 'stop') memberRoom ? store.stopOwn(botId) : store.stop(botId, tasks ? null : place)
                    else if (trailing === 'call') onCall?.()
                    else submit()
                  }}
                >
                  {followUp && trailing === 'send' ? 'Queue' : (['stop.fill', 'waveform', 'arrow.up'] as const).map((name) => (
                    <span key={name} aria-hidden="true" className={`composer-symbol ${name === symbol ? 'active' : ''}`}>
                      <Icon name={name} size={name === 'stop.fill' ? 12 : name === 'waveform' ? 15 : 14} weight="bold" />
                    </span>
                  ))}
                </button>
              </div>
            </div>
          </div>
        </div>
      </VStack>
    </>
  )
}

/** Keep the outgoing row until its height/fade transition finishes. */
function ComposerReveal({ open, children }: { open: boolean; children: ReactNode }) {
  const { mounted, shown } = usePresence(open)
  const last = useRef(children)
  if (open) last.current = children
  return <div className={`composer-reveal ${shown ? 'shown' : ''}`} inert={!open}>
    <div>{mounted ? (open ? children : last.current) : null}</div>
  </div>
}
