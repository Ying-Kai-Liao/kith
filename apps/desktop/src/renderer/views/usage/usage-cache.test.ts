import { describe, expect, it } from 'vitest'
import type { BotStore } from '../../store/bot-store'
import { begin, cached, remember } from './usage-cache'

describe('usage cache', () => {
  it('keeps the last answer per computer so a reopened page shows it at once', () => {
    const a = {} as BotStore
    const b = {} as BotStore
    expect(cached(a, 'report:month')).toBeNull()
    remember(a, 'report:month', { total: 5 })
    expect(cached(a, 'report:month')).toEqual({ total: 5 })
    expect(cached(a, 'report:week')).toBeNull()
    expect(cached(b, 'report:month')).toBeNull()
    remember(a, 'report:month', { total: 6 })
    expect(cached(a, 'report:month')).toEqual({ total: 6 })
  })

  it('drops an older read that lands after a newer one', () => {
    const a = {} as BotStore
    const first = begin(a, 'k')
    const second = begin(a, 'k')
    remember(a, 'k', 'B', second)
    remember(a, 'k', 'A', first)
    expect(cached(a, 'k')).toBe('B')
  })

  it('counts an owner write as newest over a read still in flight', () => {
    const a = {} as BotStore
    const read = begin(a, 'k')
    remember(a, 'k', 'saved')
    remember(a, 'k', 'old', read)
    expect(cached(a, 'k')).toBe('saved')
  })
})
