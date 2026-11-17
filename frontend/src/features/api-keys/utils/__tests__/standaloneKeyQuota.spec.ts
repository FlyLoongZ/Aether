import { describe, expect, it } from 'vitest'

import { buildStandaloneKeyQuotaFields } from '@/features/api-keys/utils/standaloneKeyQuota'

describe('buildStandaloneKeyQuotaFields', () => {
  it('sends the unlimited flag instead of only nulling the balance', () => {
    const result = buildStandaloneKeyQuotaFields(true, 10)

    expect(result).toEqual({
      ok: true,
      fields: { unlimited_balance: true, initial_balance_usd: null },
    })
    // The backend reads "both absent" as an error; at least one must be present.
    if (result.ok) {
      expect(result.fields.unlimited_balance === true || result.fields.initial_balance_usd !== null).toBe(true)
    }
  })

  it('keeps the balance when the key stays limited', () => {
    expect(buildStandaloneKeyQuotaFields(false, 12.5)).toEqual({
      ok: true,
      fields: { unlimited_balance: false, initial_balance_usd: 12.5 },
    })
  })

  it('rejects a limited key without a positive balance', () => {
    for (const balance of [undefined, null, 0, -1, Number.NaN, Number.POSITIVE_INFINITY]) {
      expect(buildStandaloneKeyQuotaFields(false, balance)).toEqual({
        ok: false,
        reason: 'initial_balance_required',
      })
    }
  })

  it('ignores the balance input while unlimited is on', () => {
    expect(buildStandaloneKeyQuotaFields(true, 0)).toEqual({
      ok: true,
      fields: { unlimited_balance: true, initial_balance_usd: null },
    })
  })
})
