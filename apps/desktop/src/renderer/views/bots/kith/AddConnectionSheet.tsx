import { useEffect, useState } from 'react'
import { Button, CardForm, CardSection, Spinner } from '../../../components/Controls'
import { ModalHeader, SheetPage, useDismiss } from '../../../components/Overlay'
import { useStore } from '../../../store/context'
import { OPEN_EXTENSIONS } from '../../../lib/extensions-event'
import { errorText, market, type InstalledConnector } from '../../marketplace/market-models'
import { ErrorText, ServiceLogo } from '../../marketplace/pieces'

/**
 * The connectors installed on this Mac that the agent does not have yet, each with Add (`kith <agent> connect`).
 * Installing a new one is the Extensions page's job, so its link sits at the foot.
 */
export function AddConnectionSheet({ botId, agentName, has, added }: { botId: string; agentName: string; has: ReadonlySet<string>; added: () => void }) {
  const store = useStore()
  const dismiss = useDismiss()
  const [items, setItems] = useState<InstalledConnector[] | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [adding, setAdding] = useState<string | null>(null)

  useEffect(() => {
    let live = true
    void (async () => {
      try {
        const got = await market.connectors(await store.ready())
        if (live) setItems(got)
      } catch (e) {
        if (live) setError(errorText(e))
      }
    })()
    return () => { live = false }
  }, [])

  const add = async (c: InstalledConnector) => {
    if (adding) return
    setAdding(c.id)
    setError(null)
    try {
      await (await store.ready()).kithConnect(botId, c.id)
      added()
      dismiss()
    } catch (e) {
      setError(errorText(e))
      setAdding(null)
    }
  }

  const left = (items ?? []).filter((c) => !has.has(c.id))
  return (
    <SheetPage>
      <ModalHeader title="Add a connection" />
      <CardForm>
        <CardSection title="From the ones installed" footer={`${agentName} can use what is added here.`}>
          {!items && !error ? <p className="kith-muted kith-loading" role="status"><Spinner size={12} /> Reading…</p> : null}
          {items && !left.length ? <p className="kith-muted">Nothing else is installed on this Mac.</p> : null}
          {left.map((c) => (
            <div className="kith-tool" key={c.id}>
              <ServiceLogo name={c.name} registryName={c.registryName} size={28} />
              <div className="kith-tool-text">
                <strong className="kith-ellipsis">{c.name}</strong>
                {c.description ? <p className="kith-muted kith-ellipsis" title={c.description}>{c.description}</p> : null}
              </div>
              {adding === c.id ? <Spinner size={12} /> : <Button kind="secondary" disabled={adding !== null} onClick={() => void add(c)}>Add</Button>}
            </div>
          ))}
        </CardSection>
        {error ? <CardSection><ErrorText text={error} /></CardSection> : null}
        <CardSection>
          <button className="plain-link" onClick={() => { dismiss(); window.dispatchEvent(new Event(OPEN_EXTENSIONS)) }}>Browse Extensions</button>
        </CardSection>
      </CardForm>
    </SheetPage>
  )
}
