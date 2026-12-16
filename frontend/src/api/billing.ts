import apiClient from './client'

export type BillingDurationUnit = 'day' | 'month' | 'year' | 'custom'
export type BillingPurchaseLimitScope = 'active_period' | 'lifetime' | 'unlimited'
export type WalletCreditBucket = 'recharge' | 'gift'

export interface WalletCreditEntitlement {
  type: 'wallet_credit'
  replacement_group?: string
  amount_usd: number
  balance_bucket?: WalletCreditBucket
}

export interface DailyQuotaEntitlement {
  type: 'daily_quota'
  replacement_group?: string
  daily_quota_usd: number
  reset_timezone?: string
  carry_over?: boolean
  allow_wallet_overage?: boolean
}

export interface MembershipGroupEntitlement {
  type: 'membership_group'
  replacement_group?: string
  grant_user_groups: string[]
}

export type UsagePolicyMetric = 'request_count' | 'concurrency' | 'actual_cost_usd'
export type UsagePolicyEnforcement = 'hard_cap'

export type UsagePolicyWindow =
  | { kind: 'rolling'; seconds: number }
  | { kind: 'calendar_day'; timezone?: string }
  | { kind: 'calendar_week'; timezone?: string; week_start?: number }
  | { kind: 'calendar_month'; timezone?: string }
  | { kind: 'subscription_period' }
  | { kind: 'concurrent' }

export interface UsagePolicyRule {
  metric: UsagePolicyMetric
  window: UsagePolicyWindow
  limit: number
  enforcement?: UsagePolicyEnforcement
}

export interface UsagePolicyEntitlement {
  type: 'usage_policy'
  policy_id?: string
  name?: string
  replacement_group?: string
  rules: UsagePolicyRule[]
}

export type BillingEntitlement =
  | WalletCreditEntitlement
  | DailyQuotaEntitlement
  | MembershipGroupEntitlement
  | UsagePolicyEntitlement

export interface BillingPlan {
  id: string
  title: string
  description?: string | null
  price_amount: number
  price_currency: string
  duration_unit: BillingDurationUnit
  duration_value: number
  enabled: boolean
  sort_order: number
  max_active_per_user: number
  purchase_limit_scope: BillingPurchaseLimitScope
  entitlements: BillingEntitlement[]
  created_at?: string | null
  updated_at?: string | null
}

export interface BillingPlanWriteRequest {
  title: string
  description?: string | null
  price_amount: number
  price_currency: string
  duration_unit: BillingDurationUnit
  duration_value: number
  enabled: boolean
  sort_order: number
  max_active_per_user: number
  purchase_limit_scope: BillingPurchaseLimitScope
  entitlements: BillingEntitlement[]
}

export interface BillingPlanListResponse {
  items: BillingPlan[]
  total: number
}

export interface UserPlanEntitlement {
  id: string
  user_id: string
  plan_id: string
  payment_order_id: string
  status: string
  starts_at: string | null
  expires_at: string | null
  entitlements: BillingEntitlement[]
  active?: boolean
  created_at?: string | null
  updated_at?: string | null
}

export interface UserPlanEntitlementsResponse {
  items: UserPlanEntitlement[]
  total: number
}

export const adminBillingPlansApi = {
  async list(): Promise<BillingPlanListResponse> {
    const response = await apiClient.get<BillingPlanListResponse>('/api/admin/billing/plans')
    return response.data
  },

  async create(payload: BillingPlanWriteRequest): Promise<BillingPlan> {
    const response = await apiClient.post<BillingPlan>('/api/admin/billing/plans', payload)
    return response.data
  },

  async update(planId: string, payload: BillingPlanWriteRequest): Promise<BillingPlan> {
    const response = await apiClient.put<BillingPlan>(`/api/admin/billing/plans/${planId}`, payload)
    return response.data
  },

  async setStatus(planId: string, enabled: boolean): Promise<BillingPlan> {
    const response = await apiClient.patch<BillingPlan>(`/api/admin/billing/plans/${planId}/status`, { enabled })
    return response.data
  },

  async delete(planId: string): Promise<void> {
    await apiClient.delete(`/api/admin/billing/plans/${planId}`)
  },
}

export const billingApi = {
  async listPlans(): Promise<BillingPlanListResponse> {
    const response = await apiClient.get<BillingPlanListResponse>('/api/billing/plans')
    return response.data
  },

  async listEntitlements(): Promise<UserPlanEntitlementsResponse> {
    const response = await apiClient.get<UserPlanEntitlementsResponse>('/api/billing/entitlements')
    return response.data
  },
}
