/**
 * The two quota fields the standalone-key create/update endpoints take.
 *
 * The backend refuses a request that omits both: it must see either a finite
 * `initial_balance_usd` or an explicit `unlimited_balance: true`, because a
 * missing pair used to mean "unlimited" and a typo then produced a key that
 * spends without limit. Sending `initial_balance_usd: null` without the boolean
 * is therefore still "both missing", which is what made the unlimited switch
 * fail on create while switching an existing key to unlimited worked.
 */
export interface StandaloneKeyQuotaFields {
  unlimited_balance: boolean
  initial_balance_usd: number | null
}

export type StandaloneKeyQuotaResult =
  | { ok: true; fields: StandaloneKeyQuotaFields }
  | { ok: false; reason: 'initial_balance_required' }

export function buildStandaloneKeyQuotaFields(
  unlimited: boolean,
  initialBalanceUsd: number | null | undefined
): StandaloneKeyQuotaResult {
  if (unlimited) {
    return { ok: true, fields: { unlimited_balance: true, initial_balance_usd: null } }
  }
  if (initialBalanceUsd == null || !Number.isFinite(initialBalanceUsd) || initialBalanceUsd <= 0) {
    return { ok: false, reason: 'initial_balance_required' }
  }
  return { ok: true, fields: { unlimited_balance: false, initial_balance_usd: initialBalanceUsd } }
}
