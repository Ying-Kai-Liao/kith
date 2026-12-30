import { useState } from 'react'
import { calledName, sentenceName } from '@shared/person-name'
import { BUDGET_PRESETS, money, personCapUsed, type PersonCap } from '@shared/usage-limits'
import { Icon } from '../../components/Icon'
import { ModalHeader, SheetPage } from '../../components/Overlay'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import type { BotStore } from '../../store/bot-store'
import { peopleFor } from '../../store/people-store'
import { InkButton, TextButton } from './Ink'
import '../usage/spend.css'
import './people.css'

/** The amount a custom field means: a positive number, or null while it is empty or not one. */
export const customAmount = (text: string): number | null => {
  const n = Number(text)
  return text.trim() && Number.isFinite(n) && n > 0 ? n : null
}

/**
 * One monthly limit for the person over all their agents: No limit, the presets of the agent limit sheet, or a custom
 * amount. Done saves it and goes back; the host's reason stays on the page when it can't.
 */
export function PersonLimitPage({ store, personId, name, cap, onBack }: { store: BotStore; personId: string; name: string; cap: PersonCap; onBack: () => void }) {
  const people = peopleFor(store)
  useModel(people)
  const known = cap.budget === null || (BUDGET_PRESETS as readonly number[]).includes(cap.budget)
  const [limit, setLimit] = useState<number | null>(cap.budget)
  const [custom, setCustom] = useState(known ? '' : String(cap.budget))
  const [customOn, setCustomOn] = useState(!known)
  const amount = customAmount(custom)
  const invalid = customOn && amount === null
  const chosen = customOn ? amount : limit
  const done = async () => {
    if (people.busy || invalid) return
    if (await people.setLimit(personId, chosen)) onBack()
  }
  const preset = (value: number | null, label: string) => (
    <button key={label} className={`sp-preset ${!customOn && limit === value ? 'on' : ''}`} aria-pressed={!customOn && limit === value} onClick={() => { setCustomOn(false); setLimit(value) }}>{label}</button>
  )
  return (
    <SheetPage>
      <ModalHeader title="Monthly limit" subtitle={`${sentenceName(calledName(name))}, across all agents`} />
      <VStack gap={12} className="people-body">
        <div className="sp-presets" role="group" aria-label="Monthly limit">
          {preset(null, 'No limit')}
          {BUDGET_PRESETS.map((p) => preset(p, money(p)))}
          <button className={`sp-preset ${customOn ? 'on' : ''}`} aria-pressed={customOn} onClick={() => setCustomOn(true)}>Custom</button>
        </div>
        {customOn ? (
          <label className="sp-custom">
            <span>$</span>
            <input autoFocus inputMode="decimal" value={custom} onChange={(e) => setCustom(e.target.value.replace(/[^0-9.]/g, ''))} aria-label="Dollars a month" placeholder="30" />
            <span className="sp-custom-unit">a month</span>
          </label>
        ) : null}
        <Text size="footnote" tone="secondary">{personCapUsed(cap)}</Text>
        {people.error ? <Text size="footnote" tone="danger">{people.error}</Text> : null}
        <InkButton onClick={() => void done()} disabled={people.busy || invalid}>{people.busy ? 'Saving…' : 'Done'}</InkButton>
        <TextButton onClick={onBack}>Cancel</TextButton>
      </VStack>
    </SheetPage>
  )
}

/** The row under Can use: "Monthly limit  $20 >". */
export function LimitRow({ value, onOpen }: { value: string; onOpen: () => void }) {
  return (
    <button className="people-row" onClick={onOpen}>
      <span className="people-row-text"><span className="people-row-name">Monthly limit</span></span>
      <span className="people-row-level">{value}</span>
      <Icon name="chevron.right" size={12} color="var(--secondary)" />
    </button>
  )
}
