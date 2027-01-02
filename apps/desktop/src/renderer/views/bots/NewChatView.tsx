import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { isGroup, type Bot } from '@shared/models'
import { BotAvatar, GroupAvatar } from '../../components/Avatar'
import { Button, ChoicePicker, Hairline, IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { SheetPage } from '../../components/Overlay'
import { parseLabels } from '@shared/room-labels'
import { getsSentence, groupRequest, lacksLine, outsideBotNote, peopleNote, pickablePeople, suggestedName, type GroupRequest } from '@shared/new-group'
import type { Person, Role } from '@shared/people'
import { missingFor, roomParts } from '@shared/room-people'
import { engineLogo, type ModelPick } from '@shared/model-pick'
import { quickEngine } from '@shared/quick-chat'
import { HStack, Spacer } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import { PersonFace } from '../../components/kith/PersonFace'
import { useStore } from '../../store/context'
import { startNewGroup } from '../../store/new-group-store'
import { peopleFor } from '../../store/people-store'
import { useRoomFaces } from '../../store/room-faces'
import { errorText } from './drafts'
import { hostModelSource } from './model-picker/host-source'
import { ModelControl } from './model-picker/ModelControl'
import { useRememberedPick } from './model-picker/use-model-lists'
import { NewAgentSheet } from './NewAgentSheet'
import { AutoTextArea, BotChip, PickChip } from './parts'
import { StartingFolderChip, type StartingPick } from './PlaceFolderPicker'
import './bots.css'

/** The key of the new person's role among the picked people's: never a person id (those have no space). */
const NEW_PERSON = 'new person'
const ROLE_CHOICES: { id: Role; label: string }[] = [{ id: 'guest', label: 'Can ask' }, { id: 'member', label: 'Can work' }]

/**
 * Desktop "new message" page (Grok Bot's compose): a To: field that searches your
 * bots or creates a new one, with ⌘1…⌘9 shortcuts, and the message box underneath.
 * Picked bots become chips in the To: field; one opens its chat, several start a
 * group chat with them (or open the one they already share). Whatever you typed is sent.
 * `group` is "New group chat": the same page, but it only gathers agents and, on a computer that takes them here
 * (`newGroupPeople`), people: it needs an agent and one more of either.
 * `quick` is "Quick chat": Kith's built-in scratch bot is already picked, and the engine, model and effort can be chosen for this chat.
 */
export function NewChatView({ group, quick = false, onClose }: { group: boolean; quick?: boolean; onClose: () => void }) {
  const store = useStore()
  const [query, setQuery] = useState('')
  const [draft, setDraft] = useState('')
  const [recipients, setRecipients] = useState<string[]>(() => (quick && store.quickChatBot ? [store.quickChatBot.id] : []))
  // A quick chat's own engine, model and effort: what was picked last on this computer pre-fills it. `usable` is what
  // is sent, Default when the remembered engine is gone.
  const [remembered, setRemembered] = useRememberedPick(store.computer.id)
  const [usable, setUsable] = useState<ModelPick | null>(remembered)
  const [picking, setPicking] = useState(false)
  const source = useMemo(() => hostModelSource(store), [store])
  // A new group chat's purpose labels, typed as "launch, q4 plan".
  const [labels, setLabels] = useState('')
  // The folder for the first message; the bot's own default shows until one is picked.
  const [startFolder, setStartFolder] = useState<StartingPick | null>(null)
  const toField = useRef<HTMLInputElement>(null)
  const chips = useRef<HTMLDivElement>(null)

  // People in the new group: who is picked, what each may do with the agents they get, and whether a new person gets a link.
  const people = useModel(peopleFor(store))
  const faces = useRoomFaces(store)
  const offersPeople = group && store.isOwner && store.hello?.newGroupPeople === true && people.supported !== false
  const [pickedIds, setPickedIds] = useState<string[]>([])
  const [link, setLink] = useState(false)
  const [roles, setRoles] = useState<Record<string, Role>>({})
  const [name, setName] = useState('')
  // The id of this Create, kept for the next try until the agents or the name change.
  const request = useRef<GroupRequest | null>(null)
  useEffect(() => {
    if (offersPeople && store.connection.kind === 'online') void people.load()
  }, [offersPeople, people, store.connection.kind])

  const [starting, setStarting] = useState(false)
  // Guest copies are read-only. Only offer writable recipients; a group can only be opened on its own, so groups go once someone's picked.
  const q = query.trim().toLowerCase()
  const picked = recipients.map((id) => store.bots.get(id)).filter((b): b is Bot => !!b)
  const groupPicked = picked.some(isGroup)
  const matches = groupPicked ? [] : store.roster.filter((b) => !recipients.includes(b.id) && !b.builtin && !b.botGuest && !(isGroup(b) && (group || recipients.length > 0)) && (!q || b.name.toLowerCase().includes(q)))

  const parts = roomParts(recipients, (id) => store.bots.get(id), () => 'Bot')
  const outside = offersPeople ? parts.outside[0] : undefined
  const pickedPeople = offersPeople && !outside ? pickedIds.map((id) => people.people.find((p) => p.personId === id && !p.revoked)).filter((p): p is Person => !!p) : []
  const withLink = offersPeople && !outside && link
  const withPeople = pickedPeople.length > 0 || withLink
  const candidates = offersPeople && !outside ? pickablePeople(people.people).filter((p) => !pickedIds.includes(p.personId) && (!q || p.name.toLowerCase().includes(q))) : []
  // An outside bot can't be in a group with people.
  const blocked = (b: Bot) => withPeople && !b.hqAgent

  const toPrompt = offersPeople ? (recipients.length || withPeople ? 'Add more' : 'Add people and agents') : group ? (recipients.length < 2 ? 'Add agents to the group' : 'Add another agent') : recipients.length ? 'Add another agent' : 'Search or make an agent'
  const placeholder = offersPeople
    ? picked.length === 0
      ? withPeople ? 'Add an agent' : 'Add an agent, then a person or another agent'
      : picked.length === 1 && !withPeople ? 'Add a person or another agent' : 'Message the group'
    : group
    ? picked.length < 2
      ? picked.length === 1 ? 'Choose one more agent' : 'Choose at least two agents'
      : 'Message the group'
    : picked.length === 0
      ? 'Message an agent'
      : picked.length === 1 && picked[0]!.builtin
        ? 'Start a quick chat'
      : `Message ${picked.map((b) => b.name).join(', ')}`

  useEffect(() => {
    toField.current?.focus()
  }, [])

  // The field stays in view as chips are added.
  useLayoutEffect(() => {
    const el = chips.current
    if (el) el.scrollTo({ left: el.scrollWidth, behavior: 'smooth' })
  }, [recipients, pickedIds, link])

  // One owner's quick chat and nobody else: the only place the engine can be picked.
  const picksModel = !group && picked.length === 1 && !!picked[0]!.builtin && store.isOwner

  // `folder`: only for one bot's own chat; a group has none.
  const open = (id: string, folder: StartingPick | null = null) => {
    const text = draft.trim()
    store.setSelection(id)
    // A quick chat is a new thread each time, with the engine, model and effort picked here.
    const engine = picksModel ? quickEngine(usable?.engine ?? '', usable?.model ?? '', usable?.effort ?? '') : null
    if (text && store.bots.get(id)?.builtin) store.send(text, id, null, [], undefined, [], true, folder?.start ?? null, null, null, engine)
    else if (text) store.send(text, id, null, [], undefined, [], false, folder?.start ?? null)
    // With nothing to send, the pick goes straight to the chat's place.
    else if (folder) store.setPlaceFolder(id, folder.start).catch((e: unknown) => store.setError(errorText(e)))
    onClose()
  }

  // Selecting a destination must never send a draft. An empty group chat can open immediately.
  const choose = (bot: Bot) => {
    if (starting || blocked(bot)) return
    if (isGroup(bot) && !draft.trim()) return open(bot.id)
    setRecipients((list) => [...list, bot.id])
    setQuery('')
    toField.current?.focus()
  }

  const choosePerson = (person: Person) => {
    if (starting) return
    setPickedIds((list) => [...list, person.personId])
    setQuery('')
    toField.current?.focus()
  }
  const removePerson = (id: string) => setPickedIds((list) => list.filter((p) => p !== id))
  const chooseLink = () => {
    setLink(true)
    toField.current?.focus()
  }

  const remove = (id: string) => {
    setRecipients((list) => list.filter((r) => r !== id))
    setStartFolder(null)
  }

  // One bot: its chat. Several: their group chat.
  const canStart = !starting && picked.length === recipients.length && picked.length >= (group && !withPeople ? 2 : 1)
  const start = () => {
    if (!canStart) return
    if (recipients.length === 1 && !withPeople) {
      if (!group) open(recipients[0]!, startFolder)
      return
    }
    setStarting(true)
    const called = (offersPeople && name.trim()) || suggestedName(picked.map((b) => b.name))
    // With people it is always a new group, and every try of this Create answers the same one.
    request.current = withPeople ? groupRequest(request.current, recipients, called) : null
    const picks = { people: pickedPeople, agents: parts.agents, roles, link: withLink ? (roles[NEW_PERSON] ?? 'guest') : null, message: draft.trim() }
    store
      .createGroup(called, '', recipients, parseLabels(labels), request.current?.id)
      .then((g) => {
        if (!withPeople) return open(g.id)
        startNewGroup(store, g.id, picks)
        store.setSelection(g.id)
        onClose()
      })
      .catch((e: unknown) => {
        setStarting(false)
        store.setError(errorText(e))
      })
  }

  // "New agent" asks for a name and a line first, then makes a kith agent; the sheet reports what kith refuses.
  const [making, setMaking] = useState(false)
  const create = () => setMaking(true)
  const made = (bot: Bot) => {
    setMaking(false)
    if (recipients.length === 0 && !group && !draft.trim()) return open(bot.id)
    // Stay here and add it to the others.
    store.setSelection(null)
    choose(bot)
  }

  // Return in To: picks the top match, or with the field empty, starts the chat.
  const submitTo = () => {
    if (q) {
      if (candidates[0]) choosePerson(candidates[0])
      else if (matches[0]) choose(matches[0])
      else create()
    } else {
      start()
    }
  }

  // ⌘1 creates, ⌘2…⌘9 pick from the list, top first; Escape closes.
  const listed = [...candidates.map((p) => () => choosePerson(p)), ...matches.map((b) => () => choose(b))]
  const shortcut = (i: number) => (i + 2 <= 9 ? i + 2 : null)
  const keys = useRef({ create, listed, onClose, making, starting, groupPicked, picking })
  keys.current = { create, listed, onClose, making, starting, groupPicked, picking }
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // The new-agent sheet, or the model popover, has the keys while it is open.
      if (keys.current.making || keys.current.starting || keys.current.picking) return
      if (e.key === 'Escape') {
        e.preventDefault()
        keys.current.onClose()
        return
      }
      if (!e.metaKey || e.shiftKey || e.altKey || e.ctrlKey) return
      const n = Number(e.key)
      if (!Number.isInteger(n) || n < 1 || n > 9) return
      e.preventDefault()
      if (keys.current.groupPicked) return
      if (n === 1) keys.current.create()
      else keys.current.listed[n - 2]?.()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])

  // A photo is read through a group they are in; anyone else has their drawn face.
  const face = (p: Person, size: number) => {
    const seat = store.roster.find((g) => isGroup(g) && faces.seated(g.id).includes(p.personId))
    return <PersonFace seed={p.userId ?? p.key ?? p.personId} sky={p.sky} name={p.name} src={seat ? faces.photo(seat.id, faces.face(seat.id, p.personId)) : null} size={size} />
  }
  // Create gives exactly what these rows name.
  const gets = [
    ...pickedPeople.map((p) => ({ id: p.personId, name: p.name, missing: missingFor(p, parts.agents), icon: face(p, 22) })),
    ...(withLink ? [{ id: NEW_PERSON, name: null, missing: parts.agents, icon: <span className="compose-gets-link"><Icon name="link" size={12} color="var(--secondary)" /></span> }] : []),
  ].filter((g) => g.missing.length)
  const note = peopleNote(pickedPeople, parts.agents, withLink)

  return (
    <SheetPage>
      <div className="compose-content" inert={starting} aria-busy={starting}>
        <HStack gap={8} className="drag compose-to">
          <Text tone="secondary" className="compose-to-label">To:</Text>
          <div ref={chips} className="chip-row no-drag">
            {picked.map((bot) => (
              <BotChip key={bot.id} bot={bot} onRemove={() => remove(bot.id)} />
            ))}
            {pickedPeople.map((p) => (
              <PickChip key={p.personId} name={p.name} icon={face(p, 20)} onRemove={() => removePerson(p.personId)} />
            ))}
            {withLink ? <PickChip name="New person" icon={<Icon name="link" size={13} color="var(--secondary)" />} onRemove={() => setLink(false)} /> : null}
            {!groupPicked ? <input
              ref={toField}
              value={query}
              placeholder={toPrompt}
              className="compose-to-input"
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.nativeEvent.isComposing || e.keyCode === 229) return
                if (e.key === 'Enter') {
                  e.preventDefault()
                  submitTo()
                } else if (e.key === 'Backspace' && !query && (recipients.length || withPeople)) {
                  // Backspace in an empty field takes the last chip back out.
                  e.preventDefault()
                  if (withLink) setLink(false)
                  else if (pickedPeople.length) removePerson(pickedPeople.at(-1)!.personId)
                  else remove(recipients[recipients.length - 1]!)
                }
              }}
            /> : null}
          </div>
          <IconButton title="Close" icon="xmark" className="no-drag" onClick={onClose} />
        </HStack>
        <Hairline />

        {!groupPicked ? <div className="compose-list">
          <PickRow shortcut={1} onClick={create} icon={
            <span className="compose-create-icon">
              <Icon name="plus" size={13} weight="medium" />
            </span>
          }>
            {query ? `New agent “${query}”` : 'New agent'}
          </PickRow>
          {offersPeople && (outside || candidates.length > 0 || !q) ? <div className="compose-heading">People</div> : null}
          {outside ? <Text as="div" size="footnote" tone="secondary" className="compose-blocked">{outsideBotNote(outside.name)}</Text> : null}
          {candidates.map((p, i) => (
            <PickRow key={p.personId} shortcut={shortcut(i)} onClick={() => choosePerson(p)} icon={face(p, 26)} note={lacksLine(missingFor(p, parts.agents))}>
              {p.name}
            </PickRow>
          ))}
          {offersPeople && !outside && !withLink && !q ? (
            <PickRow shortcut={null} onClick={chooseLink} icon={<span className="compose-create-icon"><Icon name="link" size={13} color="var(--secondary)" /></span>}>Invite with a link</PickRow>
          ) : null}
          {offersPeople && matches.length > 0 ? <div className="compose-heading">Agents</div> : null}
          {matches.map((bot, i) => (
            <PickRow key={bot.id} disabled={blocked(bot)} shortcut={shortcut(candidates.length + i)} onClick={() => choose(bot)} icon={isGroup(bot) ? <GroupAvatar members={store.members(bot)} size={26} animated={false} /> : <BotAvatar bot={bot} size={26} animated={false} />}>
              {bot.name}
            </PickRow>
          ))}
        </div> : null}

        <Spacer />

        {/* One bot, not a group: the folder its first message starts in, after the model chip for a quick chat. */}
        {!group && picked.length === 1 && !isGroup(picked[0]!) ? (
          <div className={picksModel ? 'model-row-chips' : 'place-chip-row compose-folder'}>
            {picksModel ? (
              <ModelControl
                key={store.computer.id}
                computer={store.computer.id}
                source={source}
                logo={(id) => engineLogo(store.hello?.backends ?? [], id)}
                fallbackEngine={picked[0]!.backend}
                value={remembered}
                onChange={setRemembered}
                onUsable={setUsable}
                onOpenChange={setPicking}
              />
            ) : null}
            <StartingFolderChip key={picked[0]!.id} inherited={picked[0]!.folder} value={startFolder} onChange={setStartFolder} />
          </div>
        ) : null}
        {gets.length || note ? (
          <div className="compose-people">
            {gets.length ? (
              <div className="compose-gets">
                {gets.map((g) => (
                  <div key={g.id} className="compose-gets-row">
                    {g.icon}
                    <Text tone="text" truncate grow>{getsSentence(g.name, g.missing)}</Text>
                    <ChoicePicker<Role> selection={roles[g.id] ?? 'guest'} options={ROLE_CHOICES} fill="var(--bubble-agent)" onChange={(r) => setRoles((all) => ({ ...all, [g.id]: r }))} />
                  </div>
                ))}
              </div>
            ) : null}
            {note ? <Text as="div" size="footnote" tone="secondary">{note}</Text> : null}
          </div>
        ) : null}
        {offersPeople ? (
          <div className="compose-fields">
            <input className="field-box" value={name} placeholder="Name (optional)" aria-label="Name" onChange={(e) => setName(e.target.value)} />
            <input className="field-box" value={labels} placeholder="Labels (optional)" aria-label="Labels" onChange={(e) => setLabels(e.target.value)} />
          </div>
        ) : group ? (
          <input className="field-box compose-labels" value={labels} placeholder="Labels (optional): launch, q4 plan" aria-label="Labels" onChange={(e) => setLabels(e.target.value)} />
        ) : null}
        <div className="compose-box">
          <AutoTextArea
            value={draft}
            onChange={setDraft}
            placeholder={placeholder}
            minRows={1}
            maxRows={6}
            onKeyDown={(e) => {
              // Return sends, Shift-Return adds a line; an input method's Return picks its candidate.
              if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing && e.keyCode !== 229) {
                e.preventDefault()
                start()
              }
            }}
          />
          <Button disabled={!canStart} onClick={start} className="compose-action">
            {starting ? 'Creating…' : draft.trim() ? 'Send' : group || picked.length > 1 ? 'Create group' : 'Open chat'}
          </Button>
        </div>
      </div>
      <NewAgentSheet open={making} initialName={query} onClose={() => setMaking(false)} onMade={made} />
    </SheetPage>
  )
}

function PickRow({ shortcut, onClick, icon, note, disabled, children }: { shortcut: number | null; onClick: () => void; icon: ReactNode; /** Said after the name, quieter. */ note?: string | null; disabled?: boolean; children: ReactNode }) {
  return (
    <button className="press pick-row hover fade-in" disabled={disabled} onClick={onClick}>
      {icon}
      <Text tone="text" truncate grow>{children}{note ? <span className="pick-row-note">{note}</span> : null}</Text>
      {shortcut !== null ? (
        <HStack as="span" align="stretch" gap={3}>
          <span className="key-cap">⌘</span>
          <span className="key-cap">{shortcut}</span>
        </HStack>
      ) : null}
    </button>
  )
}
