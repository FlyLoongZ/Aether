<template>
  <PageContainer>
    <PageHeader
      :title="t('nav.billingCenter')"
      :description="t('ui.contactAdministratorToActivatePlan')"
    />

    <div class="mt-6 space-y-6">
      <div
        v-if="loading"
        class="py-16"
      >
        <LoadingState :message="t('ui.loadingPlans')" />
      </div>

      <template v-else>
        <CardSection
          :title="t('ui.currentBenefits')"
          :description="t('ui.onlyActivePlanBenefitsAreShown')"
        >
          <div
            v-if="activeEntitlements.length"
            class="grid grid-cols-1 gap-3 lg:grid-cols-2"
          >
            <div
              v-for="item in activeEntitlements"
              :key="item.id"
              class="rounded-lg border border-border/60 bg-muted/20 p-4"
            >
              <div class="flex items-start justify-between gap-3">
                <div>
                  <div class="font-medium">
                    {{ planTitle(item.plan_id) }}
                  </div>
                  <div class="mt-1 text-xs text-muted-foreground">
                    {{ formatDateShort(item.starts_at) }} - {{ formatDateShort(item.expires_at) }}
                  </div>
                </div>
                <Badge variant="success">
                  {{ t('ui.active') }}
                </Badge>
              </div>
              <div class="mt-3 flex flex-wrap gap-1.5">
                <Badge
                  v-for="(label, index) in entitlementLabels(item.entitlements)"
                  :key="`${label}-${index}`"
                  variant="outline"
                >
                  {{ label }}
                </Badge>
              </div>
            </div>
          </div>
          <EmptyState
            v-else
            :title="t('ui.noActivePlans')"
            :description="t('ui.activeBenefitsWillAppearHereAfterYouPurchaseAPlan')"
          />
        </CardSection>

        <CardSection
          :title="t('ui.plans')"
          :description="t('ui.contactAdministratorToActivatePlan')"
        >
          <div class="grid grid-cols-1 gap-4 xl:grid-cols-3">
            <Card
              v-for="plan in packagePlans"
              :key="plan.id"
              class="flex flex-col p-5"
            >
              <div class="flex items-start justify-between gap-3">
                <div>
                  <h3 class="text-base font-semibold">
                    {{ plan.title }}
                  </h3>
                  <p class="mt-1 min-h-[32px] text-xs text-muted-foreground">
                    {{ plan.description || t('ui.standardPlan') }}
                  </p>
                </div>
                <Badge variant="outline">
                  {{ formatBillingPlanDuration(plan.duration_unit, plan.duration_value) }}
                </Badge>
              </div>

              <div class="mt-5 flex flex-wrap gap-1.5">
                <Badge
                  v-for="(label, index) in entitlementLabels(plan.entitlements)"
                  :key="`${label}-${index}`"
                  variant="outline"
                >
                  {{ label }}
                </Badge>
              </div>

              <div class="mt-5 flex-1" />

              <p class="mt-5 text-xs text-muted-foreground">
                {{ t('ui.contactAdministratorToActivatePlan') }}
              </p>
            </Card>

            <div
              v-if="packagePlans.length === 0"
              class="xl:col-span-3"
            >
              <EmptyState
                :title="t('ui.noPlans')"
                :description="t('ui.plansWillAppearHereAfterAnAdministratorPublishesThem')"
              />
            </div>
          </div>
        </CardSection>
      </template>
    </div>
  </PageContainer>
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import {
  billingApi,
  type BillingEntitlement,
  type BillingPlan,
  type UserPlanEntitlement,
} from '@/api/billing'
import { Badge, Card } from '@/components/ui'
import { EmptyState, LoadingState } from '@/components/common'
import { CardSection, PageContainer, PageHeader } from '@/components/layout'
import { useToast } from '@/composables/useToast'
import { useI18n } from '@/i18n'
import { parseApiError } from '@/utils/errorParser'
import {
  usagePolicyEntitlementLabels,
  formatBillingPlanDuration,
  hasPackageEntitlement,
} from '@/utils/billingEntitlements'
import { log } from '@/utils/logger'
import { formatDateShort } from '@/utils/format'

const { error: showError } = useToast()
const { t } = useI18n()

const loading = ref(true)
const plans = ref<BillingPlan[]>([])
const entitlements = ref<UserPlanEntitlement[]>([])

const activeEntitlements = computed(() =>
  entitlements.value.filter((item) =>
    item.active !== false
    && item.status === 'active'
    && hasPackageEntitlement(item.entitlements)
  )
)

const packagePlans = computed(() =>
  plans.value.filter((plan) => hasPackageEntitlement(plan.entitlements))
)

onMounted(async () => {
  await Promise.all([
    loadPlans(),
    loadEntitlements(),
  ])
  loading.value = false
})

async function loadPlans() {
  try {
    const response = await billingApi.listPlans()
    plans.value = response.items
  } catch (err) {
    log.error('加载套餐失败:', err)
    showError(parseApiError(err, t('ui.failedToLoadPlans')))
  }
}

async function loadEntitlements() {
  try {
    const response = await billingApi.listEntitlements()
    entitlements.value = response.items
  } catch (err) {
    log.error('加载套餐权益失败:', err)
    showError(parseApiError(err, t('ui.failedToLoadPlanBenefits')))
  }
}

function planTitle(planId: string): string {
  return plans.value.find((plan) => plan.id === planId)?.title || planId
}

function entitlementLabels(items: BillingEntitlement[]): string[] {
  return (items || []).flatMap((item) => {
    if (item.type === 'wallet_credit') {
      return `附赠余额 $${Number(item.amount_usd || 0).toFixed(2)}`
    }
    if (item.type === 'daily_quota') {
      return `每日 $${Number(item.daily_quota_usd || 0).toFixed(2)}`
    }
    if (item.type === 'membership_group') {
      return `会员组 ${item.grant_user_groups.join(', ')}`
    }
    if (item.type === 'usage_policy') {
      return usagePolicyEntitlementLabels(item)
    }
    return []
  })
}
</script>
