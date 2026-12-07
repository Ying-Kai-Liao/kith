import { describe, expect, it } from 'vitest'
import type { BotStore } from '../../store/bot-store'
import { cached, remember } from './usage-cache'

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
})
