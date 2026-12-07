import { useEffect, useMemo, useState } from 'react'
import { scanLine } from '@shared/people-share'
import { DropdownMenu, SegmentedChoice } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { SkyPatch } from '../../components/kith/BotAvatar'
import { Dialog, ModalHeader, Sheet, SheetPage } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import { account, useAccount } from '../../store/account'
import { AddPeopleModel, displayName, type AddPeopleDeps } from '../../store/add-people'
import type { BotStore } from '../../store/bot-store'
import { appAddPeopleDeps } from '../../store/people-cloud'
import { SharePanel } from './SharePanel'
import { InkButton, TextButton } from './Ink'
import { QrImage } from './QrImage'
import './people.css'

type Tab = 'code' | 'paste'

/** Add people (design people-share 2.3): this account's code to show, or a pasted link to add. No Scan on the Mac. */
export function AddPeopleSheet({ open, onClose, store, deps }: { open: boolean; onClose: () => void; store: BotStore | null; deps?: AddPeopleDeps }) {
  return (
    <Sheet className="settings-sheet" open={open} onClose={onClose} width={420}>
      {open ? <AddPeopleBody store={store} deps={deps} onDone={onClose} /> : null}
    </Sheet>
  )
}

export function AddPeopleBody({ store, deps, onDone, initialTab = 'code', pasted, model: given }: { store: BotStore | null; deps?: AddPeopleDeps; onDone: () => void; initialTab?: Tab; /** A model already driven (the dev gallery). */ model?: AddPeopleModel; /** A link that arrived (a deep link, the demo): looked up at once, like a paste. */ pasted?: string }) {
  const model = useMemo(() => given ?? new AddPeopleModel(deps ?? appAddPeopleDeps()), [deps, given])
  useModel(model)
  const acct = useAccount()
  const [tab, setTab] = useState<Tab>(initialTab)
  const [sharing, setSharing] = useState<{ userId: string; name: string } | null>(null)
  useEffect(() => void model.loadMine(), [model])
  useEffect(() => void (pasted && model.paste(pasted)), [model, pasted])
  // A link pasted while signed out goes on once the account is.
  useEffect(() => void (acct.isSignedIn && model.resume()), [model, acct.isSignedIn])

  if (sharing && store) {
    return <SharePanel store={store} userId={sharing.userId} name={sharing.name} firstShare onDone={onDone} />
  }
  const phase = model.phase
  return (
    <SheetPage>
      <ModalHeader title="Add people" />
      <VStack gap={14} className="people-body">
        <SegmentedChoice<Tab> selection={tab} options={[{ id: 'code', label: 'My code' }, { id: 'paste', label: 'Paste a link' }]} onChange={(t) => { setTab(t); model.dismiss() }} />
        {tab === 'code' ? <MyCode model={model} /> : (
          <PasteLink
            model={model}
            signedIn={acct.isSignedIn}
            onShare={store ? (userId, name) => setSharing({ userId, name }) : undefined}
            onDone={onDone}
          />
        )}
        {phase.kind === 'line' && tab === 'paste' ? <Text size="callout" tone="secondary" role="status">{phase.text}</Text> : null}
      </VStack>
    </SheetPage>
  )
}

function MyCode({ model }: { model: AddPeopleModel }) {
  const [confirming, setConfirming] = useState(false)
  const id = account.user?.userId ?? 'me'
  // The Mac knows this account by its sign-in, not by a name: no name is shown rather than an address.
  const mine = model.mine
  return (
    <VStack gap={14} align="center">
      <div className="people-card">
        <span className="people-card-face"><SkyPatch id={id} you size={44} /></span>
        {mine ? (
          <span style={{ opacity: model.resetting ? 0.3 : 1 }}>
            <QrImage value={mine.link} label="Your code" face={<SkyPatch id={id} you size={36} />} />
          </span>
        ) : model.mineFailed ? (
          <TextButton onClick={() => void model.loadMine()}>Couldn't load your code. Try again</TextButton>
        ) : (
          <div className="people-qr" style={{ width: 196, height: 196 }} />
        )}
        <Text size="callout" tone="secondary">{scanLine(null)}</Text>
      </div>
      <HStack gap={8} className="people-actions">
        <CopyLink link={mine?.link ?? null} />
        <DropdownMenu
          title="More"
          className="people-more"
          items={() => [{ title: 'Reset my code', icon: 'arrow.counterclockwise', destructive: true, action: () => setConfirming(true) }]}
        >
          <Icon name="ellipsis" size={16} />
        </DropdownMenu>
      </HStack>
      {model.resetFailed ? <Text size="footnote" tone="danger">Couldn't reset. Check your connection and try again.</Text> : null}
      <Dialog
        open={confirming}
        title="Reset my code?"
        message="The old code and link stop working. People you already added stay."
        actions={[{ title: 'Reset my code', destructive: true, action: () => void model.reset() }]}
        onClose={() => setConfirming(false)}
      />
    </VStack>
  )
}

function CopyLink({ link }: { link: string | null }) {
  const [copied, setCopied] = useState(false)
  return <InkButton onClick={() => { if (link) { window.kith.app.copy(link); setCopied(true) } }} disabled={!link}>{copied ? 'Copied' : 'Copy link'}</InkButton>
}

function PasteLink({ model, signedIn, onShare, onDone }: { model: AddPeopleModel; signedIn: boolean; onShare?: (userId: string, name: string) => void; onDone: () => void }) {
  const [text, setText] = useState('')
  const phase = model.phase
  if (phase.kind === 'confirm') {
    const name = displayName(phase.person)
    return (
      <VStack gap={10} align="center">
        <div className="people-card">
          <span className="people-card-face"><SkyPatch id={phase.person.userId} size={44} /></span>
          <Text weight="semibold">{name}</Text>
        </div>
        <InkButton onClick={() => void model.confirm()}>{`Add ${name}`}</InkButton>
        <TextButton onClick={() => model.dismiss()}>Cancel</TextButton>
      </VStack>
    )
  }
  if (phase.kind === 'added') {
    const name = displayName(phase.person)
    return (
      <VStack gap={14} align="center">
        <Text weight="semibold">{`You added ${name}`}</Text>
        {onShare ? <InkButton onClick={() => onShare(phase.person.userId, name)}>{`Share an agent with ${name}`}</InkButton> : null}
        <TextButton onClick={onDone}>Done</TextButton>
      </VStack>
    )
  }
  const working = phase.kind === 'working'
  return (
    <VStack gap={10}>
      <input
        className="settings-input people-link-input"
        placeholder="Paste a link"
        value={text}
        aria-label="Link"
        autoFocus
        onChange={(e) => setText(e.target.value)}
        onPaste={(e) => {
          // A pasted link is looked up at once; typing waits for Add.
          const pasted = e.clipboardData.getData('text')
          if (pasted) {
            e.preventDefault()
            setText(pasted)
            void model.paste(pasted)
          }
        }}
        onKeyDown={(e) => e.key === 'Enter' && text.trim() && void model.paste(text)}
      />
      {phase.kind === 'waiting' ? <Text size="callout" tone="secondary" role="status">Sign in to add this person. Your link is kept until you do.</Text> : null}
      <InkButton onClick={() => void model.paste(text)} disabled={!text.trim() || working}>{working ? 'Looking…' : 'Add'}</InkButton>
      {!signedIn && phase.kind !== 'waiting' ? <Text size="footnote" tone="secondary">Sign in to Kith to add people.</Text> : null}
    </VStack>
  )
}
