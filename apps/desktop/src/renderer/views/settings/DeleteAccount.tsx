import { useEffect, useState } from 'react'
import { deleteOutcome, deleteWords, outcomeWords, type DeletePreview, type DeleteWords, type LinkedChats } from '@shared/delete-account'
import { cloudRole } from '@shared/relay'
import { Button, CardSection, Spinner } from '../../components/Controls'
import { PersonFace } from '../../components/kith/PersonFace'
import { Dialog } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { pref } from '../../lib/prefs'
import { useAccount } from '../../store/account'
import type { AppModel } from '../../store/app-model'
import { call, CloudError } from '../../store/cloud'
import { useApp } from '../../store/context'
import './delete-account.css'

/** The clouds that have answered the preview: only they can delete an account, so the row stays hidden for any other. */
const canDelete = pref<string[]>('cloudsThatDelete', [])

export type DeletePhase =
  | { step: 'ask'; words: DeleteWords }
  | { step: 'busy' }
  | { step: 'failed' | 'unsure' | 'done'; text: string }

interface Asked {
  userId: string
  macs: string[]
}

/** Settings › Account's last card. Always mounted: the account is gone from the page before the person has read the result. */
export function DeleteAccount() {
  const app = useApp()
  const account = useAccount()
  const userId = account.user?.userId ?? null
  const cloudURL = account.cloudURL
  const [offered, setOffered] = useState(false)
  const [loading, setLoading] = useState(false)
  const [asked, setAsked] = useState<Asked | null>(null)
  const [phase, setPhase] = useState<DeletePhase | null>(null)
  const [unsure, setUnsure] = useState(false)

  useEffect(() => {
    if (!userId || !cloudURL) return setOffered(false)
    setOffered(canDelete.get().includes(cloudURL))
    void preview(cloudURL).then(() => setOffered(canDelete.get().includes(cloudURL)))
  }, [userId, cloudURL])

  const ask = async () => {
    if (!userId || !cloudURL || loading) return
    setLoading(true)
    const [names, linked] = await Promise.all([preview(cloudURL), linkedChats(app)])
    setLoading(false)
    const mine = app.cloud.computers.filter((c) => cloudRole(c.role) === 'owner')
    const macs = names?.macs ?? mine.map((c) => c.name)
    setUnsure(false)
    setAsked({ userId, macs })
    setPhase({ step: 'ask', words: deleteWords(names, { macs, shared: mine.length < app.cloud.computers.length }, linked) })
  }

  const run = async () => {
    if (!asked) return
    setPhase({ step: 'busy' })
    const answer = await call('deleteMe', [], { userId: asked.userId }, true).then(
      (r) => ({ ok: true as const, appleLeft: r.appleLeft ?? null }),
      (e: unknown) => ({
        ok: false as const,
        error: e instanceof CloudError ? { status: e.status, code: e.code, message: e.message, unsent: e.unsent } : { status: 0, code: 'unknown', message: null },
      }),
    )
    let outcome = deleteOutcome(answer, unsure)
    if (outcome.kind === 'unsure' && unsure) {
      // After a lost answer the account may be gone, and its session with it: then Clerk no longer lists it. A read that
      // fails changes nothing here, so the account is still held and the answer stays unsure.
      await account.refresh()
      if (!account.holds(asked.userId)) outcome = { kind: 'deleted', appleLeft: false }
    }
    if (outcome.kind !== 'deleted') {
      setUnsure(outcome.kind === 'unsure')
      return setPhase({ step: outcome.kind, text: outcomeWords(outcome, asked.macs, null) })
    }
    await account.forget(asked.userId)
    setPhase({ step: 'done', text: outcomeWords(outcome, asked.macs, account.isSignedIn ? (account.user?.email ?? 'your other account') : null) })
  }

  return (
    <>
      {userId && offered ? (
        <CardSection>
          <HStack gap={8}>
            <VStack grow className="settings-stack">
              <span>Delete account</span>
              <Text size="caption" tone="secondary">Removes your Kith account on every device</Text>
            </VStack>
            <Button kind="secondary" className="delete-account-button" disabled={loading || account.isBusy} onClick={() => void ask()}>Delete…</Button>
          </HStack>
        </CardSection>
      ) : null}
      <DeleteAccountDialog phase={phase} onDelete={() => void run()} onClose={() => setPhase(null)} />
    </>
  )
}

/** The one card of the whole delete: the question, the wait, and what came of it. */
export function DeleteAccountDialog({ phase, onDelete, onClose }: { phase: DeletePhase | null; onDelete: () => void; onClose: () => void }) {
  // Cancel has the focus in every step it is in, so Return never deletes.
  useEffect(() => document.querySelector<HTMLElement>('.dialog [data-autofocus]')?.focus(), [phase?.step])
  const step = phase?.step ?? 'ask'
  return (
    <Dialog
      open={phase !== null}
      title={step === 'busy' ? 'Deleting your account…' : step === 'ask' ? 'Delete your Kith account?' : 'Delete account'}
      message={step === 'busy' ? 'Keep Kith open.' : step === 'ask' ? 'This can’t be undone.' : <span role="status">{phase && 'text' in phase ? phase.text : null}</span>}
      actions={
        step === 'ask' ? [{ title: 'Delete account', destructive: true, keepOpen: true, action: onDelete }]
        : step === 'failed' || step === 'unsure' ? [{ title: 'Try again', keepOpen: true, action: onDelete }]
        : []
      }
      cancel={step === 'busy' ? null : step === 'done' ? 'Done' : step === 'unsure' ? 'Close' : 'Cancel'}
      onClose={onClose}
    >
      {phase?.step === 'ask' ? <Question words={phase.words} /> : null}
      {phase?.step === 'busy' ? <div className="delete-account-wait" role="status" aria-label="Deleting your account"><Spinner size={20} /></div> : null}
    </Dialog>
  )
}

function Question({ words }: { words: DeleteWords }) {
  return (
    <div className="delete-account-question">
      <section>
        <h3>What goes</h3>
        {words.goes.map((line) => <p key={line}>{line}</p>)}
        {words.loses?.faces.length ? (
          <span className="delete-account-faces">
            {words.loses.faces.map((f) => <PersonFace key={f.id} seed={f.id} name={f.name} size={28} />)}
          </span>
        ) : null}
        {words.loses ? <p>{words.loses.text}</p> : null}
      </section>
      <section>
        <h3>What stays</h3>
        {words.stays.map((line) => <p key={line}>{line}</p>)}
      </section>
    </div>
  )
}

/** The names for the question; null when they couldn't be read. What it answers also says whether this cloud can delete. */
async function preview(cloudURL: string): Promise<DeletePreview | null> {
  const others = canDelete.get().filter((u) => u !== cloudURL)
  try {
    const p = await call('deletePreview', [])
    canDelete.set([...others, cloudURL])
    return { ...p, sharers: p.sharers.map(named), people: p.people.map(named) }
  } catch (e) {
    if (e instanceof CloudError && e.code === 'notFound') canDelete.set(others)
    return null
  }
}

const named = (p: { userId: string; name?: string | null }) => ({ userId: p.userId, name: p.name ?? null })

/** Who linked a chat app on the account's computers: only the computers know, and one that is off or older can't say. */
async function linkedChats(app: AppModel): Promise<LinkedChats> {
  const owned = app.cloud.computers.filter((c) => cloudRole(c.role) === 'owner')
  const read = await Promise.all(
    owned.map(async (c) => {
      const client = app.store(c.computerId)?.client
      if (!client) return null
      const wait = new Promise<null>((done) => setTimeout(() => done(null), 3000))
      const people = await Promise.race([client.listPeople().then((r) => r.people, () => null), wait])
      return people?.every((p) => p.chats) ? people : null
    }),
  )
  const people = new Map<string, LinkedChats['people'][number]>()
  for (const p of read.flatMap((list) => list ?? [])) if (!p.revoked && p.chats?.length) people.set(p.userId ?? p.personId, { name: p.name, chats: p.chats })
  return { people: [...people.values()], all: read.every((list) => list !== null) }
}
