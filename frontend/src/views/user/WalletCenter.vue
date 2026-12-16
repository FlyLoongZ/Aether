<template>
  <div class="space-y-6 pb-8">
    <div
      v-if="loadingInitial"
      class="py-16"
    >
      <LoadingState :message="t('ui.loadingWallet')" />
    </div>

    <template v-else>
      <div class="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-4">
        <Card class="p-5 space-y-2">
          <div class="text-xs uppercase tracking-wider text-muted-foreground">
            {{ t('ui.totalAvailableBalance') }}
          </div>
          <div class="text-3xl font-bold tabular-nums">
            {{ walletBalance?.unlimited ? t('ui.unlimited9ee3c07') : formatCurrency(totalAvailableBalance) }}
          </div>
          <div class="text-xs text-muted-foreground">
            {{ t('ui.planCredit') }} {{ formatCurrency(packageBalance) }} {{ t('ui.walletBalance0970059') }} {{ formatCurrency(walletOnlyBalance) }}
          </div>
        </Card>

        <Card class="p-5 space-y-3">
          <div class="text-xs uppercase tracking-wider text-muted-foreground">
            {{ t('ui.planQuotaToday') }}
          </div>
          <div class="text-2xl font-bold tabular-nums">
            <template v-if="hasActiveDailyQuota">
              {{ formatCurrency(packageBalance) }}
            </template>
            <template v-else>
              {{ t('ui.notActivated') }}
            </template>
          </div>
          <div
            v-if="hasActiveDailyQuota"
            class="space-y-1.5"
          >
            <div class="h-1.5 overflow-hidden rounded-full bg-muted">
              <div
                class="h-full rounded-full bg-primary transition-all"
                :style="{ width: `${dailyQuotaRemainingPercent}%` }"
              />
            </div>
            <div class="text-xs text-muted-foreground">
              {{ t('ui.used') }} {{ formatCurrency(dailyQuotaUsed) }} {{ t('ui.day') }} {{ formatCurrency(dailyQuotaTotal) }}
            </div>
            <div class="text-xs text-muted-foreground">
              {{ dailyQuota?.allow_wallet_overage ? t('ui.walletBalanceIsEnabledWhenThePlanQuotaIsInsufficient') : t('ui.requestsAreRejectedWhenThePlanQuotaIsInsufficientEnable') }}
            </div>
          </div>
          <div
            v-else
            class="text-xs text-muted-foreground"
          >
            {{ t('ui.afterActivatingADailyQuotaPlanRequestsConsumeThisQuota') }}
          </div>
        </Card>

        <Card class="p-5 space-y-2">
          <div class="text-xs uppercase tracking-wider text-muted-foreground">
            {{ t('ui.walletBalance') }}
          </div>
          <div class="text-2xl font-semibold tabular-nums">
            {{ formatCurrency(walletOnlyBalance) }}
          </div>
          <div class="text-xs text-muted-foreground">
            {{ t('ui.topUpBalancec3896d4') }} {{ formatCurrency(walletBalance?.wallet?.recharge_balance) }} {{ t('ui.grantBalanceeb1a851') }} {{ formatCurrency(walletBalance?.wallet?.gift_balance) }}
          </div>
        </Card>
      </div>

      <Card class="p-5 space-y-4">
        <div class="flex items-center justify-between">
          <div>
            <h3 class="text-base font-semibold">
              {{ t('ui.redeemCodeTopUp') }}
            </h3>
            <p class="text-xs text-muted-foreground mt-1">
              {{ t('ui.enterARedeemCodeToTopUpDirectlyIntoWallet') }}
            </p>
          </div>
          <RefreshButton
            :loading="loadingTransactions"
            @click="refreshWallet"
          />
        </div>

        <div class="grid grid-cols-1 lg:grid-cols-[1fr_auto] gap-3">
          <Input
            v-model="redeemForm.code"
            :placeholder="t('ui.enterARedemptionCodeEGAbcdEfghIjklMnop')"
            autocomplete="off"
          />
          <Button
            :disabled="submittingRedeem"
            @click="submitRedeem"
          >
            {{ submittingRedeem ? t('ui.redeeming') : t('ui.redeem1f52a1f') }}
          </Button>
        </div>

        <div
          v-if="latestRedeem"
          class="rounded-xl border border-border/60 bg-muted/20 p-3 text-xs text-muted-foreground space-y-1.5"
        >
          <div>
            {{ t('ui.redeemedBatch') }} <span class="font-medium text-foreground">{{ latestRedeem.batch_name }}</span>
          </div>
          <div>
            {{ t('ui.topUpAmount') }} <span class="font-medium text-foreground">{{ formatCurrency(latestRedeem.amount_usd) }}</span>
          </div>
          <div>
            {{ t('ui.linkedOrder') }} <span class="font-mono text-foreground">{{ latestRedeem.order.order_no }}</span>
          </div>
        </div>
      </Card>

      <Card class="overflow-hidden">
        <div class="px-5 pt-5 pb-2 flex items-center justify-between">
          <div>
            <h3 class="text-base font-semibold">
              {{ t('ui.walletLedger') }}
            </h3>
            <div class="text-sm text-muted-foreground mt-1">
              {{ t('ui.total76e547a') }} {{ txTotal }} {{ t('ui.itemsf004f1d') }}
            </div>
          </div>
          <RefreshButton
            :loading="loadingTransactions"
            @click="loadTransactions"
          />
        </div>

        <div class="overflow-x-auto">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>{{ t('ui.time') }}</TableHead>
                <TableHead>{{ t('ui.typeba40014') }}</TableHead>
                <TableHead>{{ t('ui.change') }}</TableHead>
                <TableHead>{{ t('ui.balanceChanges') }}</TableHead>
                <TableHead>{{ t('ui.description') }}</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              <TableRow v-if="todayUsage">
                <TableCell class="text-xs text-muted-foreground">
                  {{ todayUsage.date || '-' }}
                </TableCell>
                <TableCell>
                  <div class="space-y-1">
                    <div class="flex items-center gap-2">
                      <Badge
                        variant="outline"
                        class="font-mono border-amber-500/40 text-amber-700 dark:text-amber-300"
                      >
                        {{ dailyUsageCategoryLabel(true) }}
                      </Badge>
                      <span class="inline-flex h-2 w-2 rounded-full bg-emerald-500 animate-pulse" />
                      <span class="text-[11px] text-muted-foreground">
                        Live
                      </span>
                    </div>
                    <div class="text-[11px] text-muted-foreground">
                      {{ todayUsage.timezone || 'UTC' }}
                    </div>
                  </div>
                </TableCell>
                <TableCell class="text-rose-600 dark:text-rose-400">
                  -{{ todayUsage.total_cost.toFixed(4) }}
                </TableCell>
                <TableCell class="text-xs text-muted-foreground">
                  {{ t('ui.dailySummary') }}
                </TableCell>
                <TableCell class="text-xs text-muted-foreground">
                  {{ todayUsage.total_requests }} {{ t('ui.requests0de6ce2') }} {{ formatTokenCount(todayUsage.input_tokens) }} / {{ formatTokenCount(todayUsage.output_tokens) }} tokens
                </TableCell>
              </TableRow>
              <template
                v-for="item in flowItems"
                :key="item.type === 'transaction' ? item.data.id : `daily-${item.data.id || item.data.date}`"
              >
                <TableRow v-if="item.type === 'transaction'">
                  <TableCell class="text-xs text-muted-foreground">
                    {{ formatDateTime(item.data.created_at) }}
                  </TableCell>
                  <TableCell>
                    <div class="space-y-1">
                      <Badge
                        variant="outline"
                        class="font-mono"
                      >
                        {{ walletTransactionCategoryLabel(item.data.category) }}
                      </Badge>
                      <div class="text-[11px] text-muted-foreground">
                        {{ walletTransactionReasonLabel(item.data.reason_code) }}
                      </div>
                    </div>
                  </TableCell>
                  <TableCell
                    :class="item.data.amount >= 0 ? 'text-emerald-600 dark:text-emerald-400' : 'text-rose-600 dark:text-rose-400'"
                  >
                    {{ item.data.amount >= 0 ? '+' : '' }}{{ item.data.amount.toFixed(4) }}
                  </TableCell>
                  <TableCell class="text-xs tabular-nums">
                    {{ item.data.balance_before.toFixed(4) }} → {{ item.data.balance_after.toFixed(4) }}
                  </TableCell>
                  <TableCell class="text-xs text-muted-foreground">
                    {{ item.data.description || '-' }}
                  </TableCell>
                </TableRow>
                <TableRow v-else>
                  <TableCell class="text-xs text-muted-foreground">
                    {{ item.data.date || '-' }}
                  </TableCell>
                  <TableCell>
                    <div class="space-y-1">
                      <Badge
                        variant="outline"
                        class="font-mono border-amber-500/40 text-amber-700 dark:text-amber-300"
                      >
                        {{ dailyUsageCategoryLabel(false) }}
                      </Badge>
                      <div class="text-[11px] text-muted-foreground">
                        {{ item.data.timezone || '-' }}
                      </div>
                    </div>
                  </TableCell>
                  <TableCell class="text-rose-600 dark:text-rose-400">
                    -{{ item.data.total_cost.toFixed(4) }}
                  </TableCell>
                  <TableCell class="text-xs text-muted-foreground">
                    {{ t('ui.dailySummary') }}
                  </TableCell>
                  <TableCell class="text-xs text-muted-foreground">
                    {{ item.data.total_requests }} {{ t('ui.requests0de6ce2') }} {{ formatTokenCount(item.data.input_tokens) }} / {{ formatTokenCount(item.data.output_tokens) }} tokens
                  </TableCell>
                </TableRow>
              </template>
              <TableRow v-if="!loadingTransactions && flowItems.length === 0">
                <TableCell
                  colspan="5"
                  class="py-10"
                >
                  <EmptyState
                    :title="t('ui.noWalletLedgerEntries')"
                    :description="t('ui.topUpsRefundsAndChargesWillAppearHere')"
                  />
                </TableCell>
              </TableRow>
            </TableBody>
          </Table>
        </div>
        <Pagination
          :current="txPage"
          :total="txTotal"
          :page-size="txPageSize"
          @update:current="handleTxPageChange"
          @update:page-size="handleTxPageSizeChange"
        />
      </Card>
    </template>
  </div>
</template>

<script setup lang="ts">
import { useI18n } from '@/i18n'
const { t } = useI18n()

import { getI18nLocale } from '@/i18n'
import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import {
  Badge,
  Button,
  Card,
  Input,
  Pagination,
  RefreshButton,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui'
import { EmptyState, LoadingState } from '@/components/common'
import {
  walletApi,
  type DailyUsageRecord,
  type FlowItem,
  type WalletBalanceResponse,
  type WalletRedeemResponse,
} from '@/api/wallet'
import { useToast } from '@/composables/useToast'
import { parseApiError } from '@/utils/errorParser'
import { log } from '@/utils/logger'
import {
  dailyUsageCategoryLabel,
  formatTokenCount,
  formatWalletCurrency as formatCurrency,
  walletTransactionCategoryLabel,
  walletTransactionReasonLabel,
} from '@/features/wallet/utils/walletDisplay'

const { success, error: showError } = useToast()

const loadingInitial = ref(true)
const loadingTransactions = ref(false)
const submittingRedeem = ref(false)

const walletBalance = ref<WalletBalanceResponse | null>(null)
const latestRedeem = ref<WalletRedeemResponse | null>(null)

const flowItems = ref<FlowItem[]>([])
const todayUsage = ref<DailyUsageRecord | null>(null)
const txTotal = ref(0)
const txPage = ref(1)
const txPageSize = ref(20)

const redeemForm = reactive({
  code: '',
})

let todayCostPollTimer: ReturnType<typeof setInterval> | null = null
let unmounted = false

const dailyQuota = computed(() => walletBalance.value?.daily_quota ?? null)
const hasActiveDailyQuota = computed(() => Boolean(dailyQuota.value?.has_active))
const walletOnlyBalance = computed(() => {
  const explicitBalance = walletBalance.value?.wallet_balance
  if (typeof explicitBalance === 'number' && Number.isFinite(explicitBalance)) {
    return explicitBalance
  }
  return Number(walletBalance.value?.balance ?? 0)
})
const packageBalance = computed(() => {
  const quotaRemaining = dailyQuota.value?.remaining_usd
  if (hasActiveDailyQuota.value && typeof quotaRemaining === 'number' && Number.isFinite(quotaRemaining)) {
    return Math.max(0, quotaRemaining)
  }
  const explicitBalance = walletBalance.value?.package_balance
  if (typeof explicitBalance === 'number' && Number.isFinite(explicitBalance)) {
    return Math.max(0, explicitBalance)
  }
  return 0
})
const totalAvailableBalance = computed(() => {
  const explicitBalance = walletBalance.value?.total_available_balance
  if (typeof explicitBalance === 'number' && Number.isFinite(explicitBalance)) {
    return explicitBalance
  }
  return walletOnlyBalance.value + packageBalance.value
})
const dailyQuotaTotal = computed(() => {
  const value = dailyQuota.value?.total_usd
  return typeof value === 'number' && Number.isFinite(value) ? Math.max(0, value) : 0
})
const dailyQuotaUsed = computed(() => {
  const value = dailyQuota.value?.used_usd
  return typeof value === 'number' && Number.isFinite(value) ? Math.max(0, value) : 0
})
const dailyQuotaRemainingPercent = computed(() => {
  if (!hasActiveDailyQuota.value || dailyQuotaTotal.value <= 0) return 0
  return Math.min(100, Math.max(0, (packageBalance.value / dailyQuotaTotal.value) * 100))
})

onMounted(async () => {
  document.addEventListener('visibilitychange', handleVisibilityChange)
  try {
    await Promise.all([loadBalance(), loadTransactions()])
    if (unmounted) return
    syncTodayCostPolling()
  } finally {
    loadingInitial.value = false
  }
})

onBeforeUnmount(() => {
  unmounted = true
  stopTodayCostPolling()
  document.removeEventListener('visibilitychange', handleVisibilityChange)
})

async function refreshWallet() {
  await Promise.all([loadBalance(), loadTransactions()])
}

async function loadBalance() {
  walletBalance.value = await walletApi.getBalance()
}

async function loadTransactions() {
  loadingTransactions.value = true
  try {
    const offset = (txPage.value - 1) * txPageSize.value
    const resp = await walletApi.getFlow({ limit: txPageSize.value, offset })
    flowItems.value = resp.items
    txTotal.value = resp.total
    todayUsage.value = resp.today_entry
  } catch (error) {
    log.error('加载钱包流水失败:', error)
    showError(parseApiError(error, t('ui.failedToLoadWalletTransactions')))
  } finally {
    loadingTransactions.value = false
  }
}

async function loadTodayCost() {
  try {
    todayUsage.value = await walletApi.getTodayCost()
  } catch (error) {
    log.error('加载今日消费失败:', error)
  }
}

function syncTodayCostPolling() {
  if (!unmounted && !document.hidden) {
    startTodayCostPolling()
  } else {
    stopTodayCostPolling()
  }
}

function startTodayCostPolling() {
  if (todayCostPollTimer) return
  todayCostPollTimer = setInterval(() => {
    void loadTodayCost()
  }, 20_000)
}

function stopTodayCostPolling() {
  if (!todayCostPollTimer) return
  clearInterval(todayCostPollTimer)
  todayCostPollTimer = null
}

function handleVisibilityChange() {
  syncTodayCostPolling()
}

async function submitRedeem() {
  if (!redeemForm.code.trim()) {
    showError(t('ui.enterARedemptionCode'))
    return
  }

  submittingRedeem.value = true
  try {
    latestRedeem.value = await walletApi.redeemCode({
      code: redeemForm.code.trim(),
    })
    redeemForm.code = ''
    success(t('ui.codeRedeemed'))
    await Promise.all([loadBalance(), loadTransactions(), loadTodayCost()])
  } catch (error) {
    log.error('兑换码充值失败:', error)
    showError(parseApiError(error, t('ui.failedToRedeemCode')))
  } finally {
    submittingRedeem.value = false
  }
}

function handleTxPageChange(page: number) {
  txPage.value = page
  void loadTransactions()
}

function handleTxPageSizeChange(size: number) {
  txPageSize.value = size
  txPage.value = 1
  void loadTransactions()
}

function formatDateTime(value: string | null | undefined): string {
  if (!value) return '-'
  return new Date(value).toLocaleString(getI18nLocale(), {
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  })
}
</script>
