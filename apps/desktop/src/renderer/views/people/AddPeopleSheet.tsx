import { useEffect, useMemo, useState } from 'react'
import { PersonFace } from '../../components/kith/PersonFace'
import { scanLine } from '@shared/people-share'
import { calledName } from '@shared/person-name'
import { Button, DropdownMenu } from '../../components/Controls'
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

/** Add people (design people-share, Mac): this account's code to show and, under it on the same sheet, a pasted link to add. No Scan and no tabs on the Mac. */
export function AddPeopleSheet({ open, onClose, store, deps }: { open: boolean; onClose: () => void; store: BotStore | null; deps?: AddPeopleDeps }) {
  return (
    <Sheet className="settings-sheet" open={open} onClose={onClose} width={420}>
      {open ? <AddPeopleBody store={store} deps={deps} onDone={onClose} /> : null}
    </Sheet>
  )
}

export function AddPeopleBody({ store, deps, onDone, pasted, model: given }: { store: BotStore | null; deps?: AddPeopleDeps; onDone: () => void; /** A model already driven (the dev gallery). */ model?: AddPeopleModel; /** A link that arrived (a deep link, the demo): looked up at once, like a paste. */ pasted?: string }) {
  const model = useMemo(() => given ?? new AddPeopleModel(deps ?? appAddPeopleDeps()), [deps, given])
  useModel(model)
  const acct = useAccount()
  const [sharing, setSharing] = useState<{ userId: string; name: string } | null>(null)
  useEffect(() => {
    if (model.phase.kind === 'waiting') void model.resume()
    else void model.loadMine()
  }, [model, acct.user?.userId])
  useEffect(() => void (pasted && model.paste(pasted)), [model, pasted])

  if (sharing && store) {
    return <SharePanel store={store} userId={sharing.userId} name={sharing.name} firstShare onDone={onDone} />
  }
  const phase = model.phase
  return (
    <SheetPage>
      <ModalHeader title="Add people" />
      <VStack gap={14} className="people-body">
        {phase.kind === 'confirm' || phase.kind === 'added' ? (
          <PasteLink model={model} onShare={store ? (userId, name) => setSharing({ userId, name }) : undefined} onDone={onDone} />
        ) : (
          <>
            {model.signedIn ? <MyCode model={model} /> : (
              <VStack gap={10} align="center">
                <SkyPatch id="me" you size={44} />
                <Text weight="semibold">Add someone on Kith</Text>
                {acct.isConfigured ? (
                  <>
                    <Text size="callout" tone="secondary">Sign in to share your QR code or accept a link.</Text>
                    <HStack gap={8}>
                      {acct.appleSignIn ? <Button kind="secondary" disabled={acct.isBusy} onClick={() => void acct.signIn('apple')}>Apple</Button> : null}
                      <Button kind="secondary" disabled={acct.isBusy} onClick={() => void acct.signIn('google')}>Google</Button>
                      <Button kind="secondary" disabled={acct.isBusy} onClick={() => void acct.signIn('github')}>GitHub</Button>
                    </HStack>
                    {acct.errorMessage ? <Text size="footnote" tone="danger">{acct.errorMessage}</Text> : null}
                  </>
                ) : (
                  <>
                    <Text size="callout" tone="secondary" className="settings-centered">Adding people requires sign-in. This build of Kith doesn’t support accounts.</Text>
                    <TextButton onClick={onDone}>Close</TextButton>
                  </>
                )}
              </VStack>
            )}
            {model.signedIn || acct.isConfigured ? <VStack gap={8} className="people-paste">
              <Text weight="semibold">Got someone’s link?</Text>
              <PasteLink model={model} onDone={onDone} />
            </VStack> : null}
          </>
        )}
        {phase.kind === 'line' ? <Text size="callout" tone="secondary" role="status">{phase.text}</Text> : null}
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
        {mine ? <Text size="callout" tone="secondary">{scanLine(null)}</Text> : null}
      </div>
      {mine ? <HStack gap={8} className="people-actions">
        <CopyLink key={mine.code} link={mine.link} />
        <DropdownMenu
          title="More"
          className="people-more"
          items={() => [{ title: 'Reset my code', icon: 'arrow.counterclockwise', destructive: true, action: () => setConfirming(true) }]}
        >
          <Icon name="ellipsis" size={16} />
        </DropdownMenu>
      </HStack> : null}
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

function PasteLink({ model, onShare, onDone }: { model: AddPeopleModel; onShare?: (userId: string, name: string) => void; onDone: () => void }) {
  const [text, setText] = useState('')
  const phase = model.phase
  if (phase.kind === 'confirm') {
    const name = displayName(phase.person)
    return (
      <VStack gap={10} align="center">
        <div className="people-card">
          <span className="people-card-face"><PersonFace seed={phase.person.userId} name={name} size={44} /></span>
          <Text weight="semibold">{name}</Text>
        </div>
        <InkButton onClick={() => void model.confirm()}>{`Add ${calledName(name)}`}</InkButton>
        <TextButton onClick={() => model.dismiss()}>Cancel</TextButton>
      </VStack>
    )
  }
  if (phase.kind === 'added') {
    const name = displayName(phase.person)
    return (
      <VStack gap={14} align="center">
        <Text weight="semibold">{`You added ${calledName(name)}`}</Text>
        {onShare ? <InkButton onClick={() => onShare(phase.person.userId, name)}>{`Share an agent with ${calledName(name)}`}</InkButton> : null}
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
      <InkButton onClick={() => void model.paste(text)} disabled={!text.trim() || working}>{working ? 'Looking…' : 'Review link'}</InkButton>
    </VStack>
  )
}
