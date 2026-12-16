<template>
  <div class="space-y-6 pb-8">
    <Card class="overflow-hidden">
      <div class="px-5 py-4 border-b border-border/60 flex flex-col gap-3 lg:flex-row lg:items-center lg:justify-between">
        <div>
          <h3 class="text-base font-semibold">
            {{ t('nav.walletManagement') }}
          </h3>
        </div>
      </div>

      <div class="px-5 py-5">
        <div
          v-if="locationId"
          class="mb-5 space-y-3 rounded-xl border border-border/60 p-4"
          data-testid="wallet-location"
          aria-live="polite"
        >
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="text-sm font-semibold">{{ locationLoading ? t('ui.locatingTarget') : locationError ? t('ui.failedToLocateTarget') : t('ui.targetLocated') }}</span>
            <div class="flex items-center gap-2">
              <Button
                variant="outline"
                size="sm"
                @click="copyLocationId"
              >
                {{ t('ui.copyId') }}
              </Button>
              <Button
                v-if="locationError"
                variant="outline"
                size="sm"
                @click="retryLocation"
              >
                {{ t('ui.retryLocatingTarget') }}
              </Button>
            </div>
          </div>
          <p class="break-all font-mono text-xs text-muted-foreground">
            {{ locationId }}
          </p>
          <p
            v-if="locationError"
            role="alert"
            class="text-sm text-rose-600"
          >
            {{ locationError }}
          </p>
          <div
            v-if="locationTarget?.kind === 'wallets'"
            class="grid gap-2 text-sm sm:grid-cols-4"
          >
            <span>{{ ownerDisplayName(locationTarget.item.owner_name, locationTarget.item.owner_type) }}</span>
            <span>{{ t('ui.topUpBalance') }} {{ formatCurrency(locationTarget.item.recharge_balance) }}</span>
            <span>{{ t('ui.grantBalance') }} {{ formatCurrency(locationTarget.item.gift_balance) }}</span>
            <span>{{ walletStatusLabel(locationTarget.item.status) }}</span>
          </div>
          <div
            v-if="locationTarget?.kind === 'orders'"
            class="grid gap-2 text-sm sm:grid-cols-3"
          >
            <span class="break-all">{{ t('ui.order') }} {{ locationTarget.item.order_no }}</span>
            <span>{{ formatCurrency(locationTarget.item.amount_usd) }}</span>
            <span>{{ paymentStatusLabel(locationTarget.item.status) }}</span>
          </div>
          <Button
            v-if="locationTarget?.kind === 'ledger'"
            variant="outline"
            size="sm"
            @click="openLedgerDrawer(locationTarget.item)"
          >
            {{ t('ui.viewTargetTransaction') }}
          </Button>
          <p class="text-xs text-muted-foreground">
            {{ t('ui.targetDetailsAreIndependentOfPaginationTheGlobalListIs') }}
          </p>
        </div>
        <Tabs v-model="activeTab">
          <TabsList class="tabs-button-list grid w-full max-w-[640px] grid-cols-3">
            <TabsTrigger value="ledger">
              {{ t('ui.walletLedger') }}
            </TabsTrigger>
            <TabsTrigger value="orders">
              {{ t('ui.order') }}
            </TabsTrigger>
            <TabsTrigger value="redeem_codes">
              {{ t('ui.redeemCodeabbb615') }}
            </TabsTrigger>
          </TabsList>

          <TabsContent
            value="ledger"
            class="mt-5 space-y-4"
          >
            <div class="flex flex-col gap-3 lg:flex-row lg:items-center lg:justify-between">
              <div class="flex flex-wrap items-center gap-2">
                <Select v-model="ledgerCategoryFilter">
                  <SelectTrigger class="w-[170px]">
                    <SelectValue :placeholder="t('ui.primaryCategory')" />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="all">
                      {{ t('ui.allCategories') }}
                    </SelectItem>
                    <SelectItem value="recharge">
                      {{ t('ui.topUp') }}
                    </SelectItem>
                    <SelectItem value="gift">
                      {{ t('ui.giftCredit') }}
                    </SelectItem>
                    <SelectItem value="adjust">
                      {{ t('ui.adjustment') }}
                    </SelectItem>
                    <SelectItem value="refund">
                      {{ t('ui.refundf1c91e1') }}
                    </SelectItem>
                  </SelectContent>
                </Select>

                <Select v-model="ledgerReasonFilter">
                  <SelectTrigger class="w-[180px]">
                    <SelectValue :placeholder="t('ui.secondaryCategory')" />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="all">
                      {{ t('ui.allSecondaryCategories') }}
                    </SelectItem>
                    <SelectItem
                      v-for="option in ledgerReasonOptions"
                      :key="option.value"
                      :value="option.value"
                    >
                      {{ option.label }}
                    </SelectItem>
                  </SelectContent>
                </Select>

                <Select v-model="ledgerOwnerFilter">
                  <SelectTrigger class="w-[170px]">
                    <SelectValue :placeholder="t('ui.ownerType')" />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="all">
                      {{ t('ui.allOwnership') }}
                    </SelectItem>
                    <SelectItem value="user">
                      {{ t('ui.userWallet') }}
                    </SelectItem>
                    <SelectItem value="api_key">
                      {{ t('ui.standaloneKeyWallet') }}
                    </SelectItem>
                  </SelectContent>
                </Select>
              </div>

              <div class="flex items-center justify-between gap-3">
                <div class="text-sm text-muted-foreground">
                  {{ t('ui.total76e547a') }} {{ ledgerTotal }} {{ t('ui.itemsf004f1d') }}
                </div>
                <RefreshButton
                  :loading="loadingLedger"
                  @click="loadLedger"
                />
              </div>
            </div>

            <div class="rounded-2xl border border-border/60 overflow-hidden bg-background">
              <div class="overflow-x-auto">
                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead>{{ t('ui.time') }}</TableHead>
                      <TableHead>{{ t('ui.owner1e9b3dc') }}</TableHead>
                      <TableHead>{{ t('ui.typeba40014') }}</TableHead>
                      <TableHead>{{ t('ui.amount') }}</TableHead>
                      <TableHead>{{ t('ui.balanceChanges') }}</TableHead>
                      <TableHead>{{ t('ui.description') }}</TableHead>
                      <TableHead class="text-right">
                        {{ t('ui.actionsed31fbb') }}
                      </TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    <TableRow
                      v-for="tx in ledgerItems"
                      :key="tx.id"
                      class="hover:bg-muted/20"
                    >
                      <TableCell class="text-xs text-muted-foreground whitespace-nowrap">
                        {{ formatDateTime(tx.created_at) }}
                      </TableCell>
                      <TableCell class="min-w-[180px]">
                        <div class="font-medium text-sm">
                          {{ ownerDisplayName(tx.owner_name, tx.owner_type) }}
                        </div>
                        <div class="text-xs text-muted-foreground mt-1 flex items-center gap-2">
                          <span>{{ ownerTypeLabel(tx.owner_type) }}</span>
                          <Badge
                            v-if="tx.wallet_status"
                            variant="outline"
                            class="text-[10px]"
                          >
                            {{ walletStatusLabel(tx.wallet_status) }}
                          </Badge>
                        </div>
                      </TableCell>
                      <TableCell>
                        <div class="space-y-1">
                          <Badge
                            variant="outline"
                            class="font-mono"
                          >
                            {{ walletTransactionCategoryLabel(tx.category) }}
                          </Badge>
                          <div class="text-[11px] text-muted-foreground">
                            {{ walletTransactionReasonLabel(tx.reason_code) }}
                          </div>
                        </div>
                      </TableCell>
                      <TableCell :class="tx.amount >= 0 ? 'text-emerald-600 dark:text-emerald-400' : 'text-rose-600 dark:text-rose-400'">
                        {{ tx.amount >= 0 ? '+' : '' }}{{ tx.amount.toFixed(4) }}
                      </TableCell>
                      <TableCell class="text-xs tabular-nums whitespace-nowrap">
                        <div>{{ tx.balance_before.toFixed(4) }} → {{ tx.balance_after.toFixed(4) }}</div>
                        <div
                          v-if="tx.recharge_balance_before !== null && tx.recharge_balance_before !== undefined && tx.gift_balance_before !== null && tx.gift_balance_before !== undefined"
                          class="text-[11px] text-muted-foreground mt-0.5"
                        >
                          {{ t('ui.paid') }} {{ Number(tx.recharge_balance_before).toFixed(4) }}→{{ Number(tx.recharge_balance_after ?? 0).toFixed(4) }} {{ t('ui.gift') }} {{ Number(tx.gift_balance_before).toFixed(4) }}→{{ Number(tx.gift_balance_after ?? 0).toFixed(4) }}
                        </div>
                      </TableCell>
                      <TableCell class="text-xs text-muted-foreground max-w-[280px] truncate">
                        {{ tx.description || '-' }}
                      </TableCell>
                      <TableCell class="text-right">
                        <Button
                          size="sm"
                          variant="outline"
                          @click="openLedgerDrawer(tx)"
                        >
                          {{ t('ui.details') }}
                        </Button>
                      </TableCell>
                    </TableRow>
                    <TableRow v-if="!loadingLedger && ledgerItems.length === 0">
                      <TableCell
                        colspan="7"
                        class="py-12"
                      >
                        <EmptyState
                          :title="t('ui.noWalletLedgerEntries')"
                          :description="t('ui.noWalletTransactionsMatchTheCurrentFilters')"
                        />
                      </TableCell>
                    </TableRow>
                  </TableBody>
                </Table>
              </div>
            </div>

            <Pagination
              :current="ledgerPage"
              :total="ledgerTotal"
              :page-size="ledgerPageSize"
              @update:current="handleLedgerPageChange"
              @update:page-size="handleLedgerPageSizeChange"
            />
          </TabsContent>


          <TabsContent
            value="orders"
            class="mt-5 space-y-4"
          >
            <div class="flex justify-end">
              <RefreshButton
                :loading="loadingOrders"
                @click="loadOrders"
              />
            </div>

            <div class="rounded-2xl border border-border/60 overflow-hidden bg-background">
              <div class="overflow-x-auto">
                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead>{{ t('ui.orderNumber') }}</TableHead>
                      <TableHead>{{ t('ui.walletName') }}</TableHead>
                      <TableHead>{{ t('ui.amount') }}</TableHead>
                      <TableHead>{{ t('ui.status6320b4a') }}</TableHead>
                      <TableHead>{{ t('ui.createdAt') }}</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    <TableRow
                      v-for="order in orders"
                      :key="order.id"
                    >
                      <TableCell class="font-mono text-xs whitespace-nowrap">
                        {{ order.order_no }}
                      </TableCell>
                      <TableCell class="min-w-[180px]">
                        <div class="text-sm font-medium">
                          {{ orderWalletName(order.wallet_id) }}
                        </div>
                        <div class="text-xs text-muted-foreground mt-1">
                          {{ orderWalletTypeLabel(order.wallet_id) }}
                        </div>
                      </TableCell>
                      <TableCell class="tabular-nums">
                        {{ formatCurrency(order.amount_usd) }}
                      </TableCell>
                      <TableCell>
                        <Badge :variant="paymentStatusBadge(order.status)">
                          {{ paymentStatusLabel(order.status) }}
                        </Badge>
                      </TableCell>
                      <TableCell class="text-xs text-muted-foreground whitespace-nowrap">
                        {{ formatDateTime(order.created_at) }}
                      </TableCell>
                    </TableRow>
                    <TableRow v-if="!loadingOrders && orders.length === 0">
                      <TableCell
                        colspan="5"
                        class="py-10"
                      >
                        <EmptyState
                          :title="t('ui.noRecords')"
                        />
                      </TableCell>
                    </TableRow>
                  </TableBody>
                </Table>
              </div>
            </div>

            <Pagination
              :current="orderPage"
              :total="orderTotal"
              :page-size="orderPageSize"
              @update:current="handleOrderPageChange"
              @update:page-size="handleOrderPageSizeChange"
            />
          </TabsContent>


          <TabsContent
            value="redeem_codes"
            class="mt-5"
          >
            <WalletRedeemCodesTab ref="redeemCodesTab" />
          </TabsContent>
        </Tabs>
      </div>
    </Card>

    <WalletLedgerDetailDrawer
      :open="showLedgerDrawer"
      :ledger="currentLedger"
      @close="closeLedgerDrawer"
    />
  </div>
</template>

<script setup lang="ts">
import { useI18n } from '@/i18n'
const { t } = useI18n()

import WalletLedgerDetailDrawer from '@/features/wallet/components/WalletLedgerDetailDrawer.vue'
import WalletRedeemCodesTab from '@/features/wallet/components/WalletRedeemCodesTab.vue'
import { useWalletLocation } from '@/features/wallet/useWalletLocation'
import { computed, onMounted, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import {
  Badge,
  Button,
  Card,
  Pagination,
  RefreshButton,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
} from '@/components/ui'
import { EmptyState } from '@/components/common'
import {
  adminWalletApi,
  type AdminLedgerTransaction,
} from '@/api/admin-wallets'
import { adminPaymentsApi } from '@/api/admin-payments'
import type { PaymentOrder } from '@/api/wallet'
import { parseApiError } from '@/utils/errorParser'
import { useToast } from '@/composables/useToast'
import { log } from '@/utils/logger'
import {
  formatWalletCurrency as formatCurrency,
  paymentStatusBadge,
  paymentStatusLabel,
  walletStatusLabel,
  walletTransactionCategoryLabel,
  walletTransactionReasonLabel,
  ownerDisplayName,
  ownerTypeLabel,
} from '@/features/wallet/utils/walletDisplay'
import { formatDateTime } from '@/utils/format'
import { useClipboard } from '@/composables/useClipboard'

type WalletManagementTab = 'ledger' | 'orders' | 'redeem_codes'
type LedgerCategory = 'recharge' | 'gift' | 'adjust' | 'refund'
type LedgerReasonOption = {
  value: string
  label: string
  category: LedgerCategory
}

const redeemCodesTab = ref<InstanceType<typeof WalletRedeemCodesTab> | null>(null)

const LEDGER_REASON_OPTIONS: LedgerReasonOption[] = [
  { value: 'topup_admin_manual', get label() { return t('ui.manualTopUp') }, category: 'recharge' },
  { value: 'topup_gateway', get label() { return t('ui.paymentTopUp') }, category: 'recharge' },
  { value: 'topup_card_code', get label() { return t('ui.codeTopUp') }, category: 'recharge' },
  { value: 'gift_initial', get label() { return t('ui.initialGiftCredit') }, category: 'gift' },
  { value: 'gift_campaign', get label() { return t('ui.promotionalGiftCredit') }, category: 'gift' },
  { value: 'gift_expire_reclaim', get label() { return t('ui.giftCreditReversal') }, category: 'gift' },
  { value: 'adjust_admin', get label() { return t('ui.manualAdjustment') }, category: 'adjust' },
  { value: 'adjust_system', get label() { return t('ui.systemAdjustment') }, category: 'adjust' },
  { value: 'refund_out', get label() { return t('ui.refundDebit') }, category: 'refund' },
  { value: 'refund_revert', get label() { return t('ui.refundRecredit') }, category: 'refund' },
]

const { error: showError } = useToast()
const { copyToClipboard } = useClipboard()
const route = useRoute()

const activeTab = ref<WalletManagementTab>('ledger')
const activeTabLoadPromises = new Map<WalletManagementTab, Promise<void>>()

const loadingLedger = ref(false)
const loadingOrders = ref(false)

const ledgerItems = ref<AdminLedgerTransaction[]>([])
const ledgerTotal = ref(0)
const ledgerPage = ref(1)
const ledgerPageSize = ref(20)
const ledgerCategoryFilter = ref('all')
const ledgerReasonFilter = ref('all')
const ledgerOwnerFilter = ref('all')
const ledgerReasonOptions = computed(() => {
  if (ledgerCategoryFilter.value === 'all') {
    return LEDGER_REASON_OPTIONS
  }
  return LEDGER_REASON_OPTIONS.filter((option) => option.category === ledgerCategoryFilter.value)
})

const orders = ref<PaymentOrder[]>([])
const orderTotal = ref(0)
const orderPage = ref(1)
const orderPageSize = ref(20)

const walletMetaMap = ref<Record<string, { ownerName: string; ownerType: 'user' | 'api_key' }>>({})

const showLedgerDrawer = ref(false)
const currentLedger = ref<AdminLedgerTransaction | null>(null)

const {
  target: locationTarget, loading: locationLoading, error: locationError,
  targetId: locationId, retry: retryLocation,
} = useWalletLocation(() => route.query, () => {
  closeLedgerDrawer()
}, (target) => {
  if (target.kind === 'ledger') openLedgerDrawer(target.item)
})

function copyLocationId() {
  void copyToClipboard(locationId.value)
}

watch([ledgerCategoryFilter, ledgerReasonFilter, ledgerOwnerFilter], () => {
  ledgerPage.value = 1
  void loadLedger()
})

watch(ledgerCategoryFilter, () => {
  if (ledgerReasonFilter.value === 'all') {
    return
  }
  const valid = ledgerReasonOptions.value.some((option) => option.value === ledgerReasonFilter.value)
  if (!valid) {
    ledgerReasonFilter.value = 'all'
  }
})

watch(
  () => route.query.tab,
  (tab) => {
    const tabValue = Array.isArray(tab) ? tab[0] : tab
    if (tabValue === 'wallets') {
      activeTab.value = 'ledger'
    } else if (isValidTab(tabValue)) {
      activeTab.value = tabValue
    }
  },
  { immediate: true }
)

onMounted(async () => {
  await loadActiveTab()
})

watch(activeTab, () => {
  void loadActiveTab()
})

function isValidTab(tab: unknown): tab is WalletManagementTab {
  return tab === 'ledger' || tab === 'orders' || tab === 'redeem_codes'
}

function loadActiveTab(): Promise<void> {
  const tab = activeTab.value
  const existing = activeTabLoadPromises.get(tab)
  if (existing) return existing

  const request = (async () => {
    switch (tab) {
      case 'orders':
        await Promise.all([loadOrders(), loadWalletMetaMap()])
        return
      case 'redeem_codes':
        return redeemCodesTab.value?.load() ?? Promise.resolve()
      default:
        return loadLedger()
    }
  })().finally(() => {
    if (activeTabLoadPromises.get(tab) === request) activeTabLoadPromises.delete(tab)
  })
  activeTabLoadPromises.set(tab, request)
  return request
}

async function loadWalletMetaMap() {
  try {
    const wallets = await adminWalletApi.listAllWallets(undefined, { cacheTtlMs: 30_000 })
    walletMetaMap.value = wallets.reduce<Record<string, { ownerName: string; ownerType: 'user' | 'api_key' }>>(
      (acc, wallet) => {
        const ownerName =
          wallet.owner_name || (wallet.owner_type === 'user' ? t('ui.unnamedUser') : t('ui.unnamedKey'))
        acc[wallet.id] = {
          ownerName,
          ownerType: wallet.owner_type,
        }
        return acc
      },
      {}
    )
  } catch (error) {
    log.error('加载钱包名称映射失败:', error)
  }
}

async function loadLedger() {
  loadingLedger.value = true
  try {
    const offset = (ledgerPage.value - 1) * ledgerPageSize.value
    const resp = await adminWalletApi.listLedger({
      category: ledgerCategoryFilter.value !== 'all' ? ledgerCategoryFilter.value : undefined,
      reason_code: ledgerReasonFilter.value !== 'all' ? ledgerReasonFilter.value : undefined,
      owner_type: ledgerOwnerFilter.value !== 'all' ? ledgerOwnerFilter.value : undefined,
      limit: ledgerPageSize.value,
      offset,
    })
    ledgerItems.value = resp.items
    ledgerTotal.value = resp.total
  } catch (error) {
    log.error('加载全局资金流水失败:', error)
    showError(parseApiError(error, '加载全局资金流水失败'))
  } finally {
    loadingLedger.value = false
  }
}

async function loadOrders() {
  loadingOrders.value = true
  try {
    const offset = (orderPage.value - 1) * orderPageSize.value
    const resp = await adminPaymentsApi.listOrders({
      limit: orderPageSize.value,
      offset,
    })
    orders.value = resp.items
    orderTotal.value = resp.total
  } catch (error) {
    log.error('加载内部订单失败:', error)
    showError(parseApiError(error, '加载内部订单失败'))
  } finally {
    loadingOrders.value = false
  }
}

function orderWalletName(walletId: string) {
  return walletMetaMap.value[walletId]?.ownerName || t('ui.unknownWallet')
}

function orderWalletTypeLabel(walletId: string) {
  const ownerType = walletMetaMap.value[walletId]?.ownerType
  if (!ownerType) return t('ui.unknownOwner')
  return ownerType === 'user' ? t('ui.userWallet') : t('ui.standaloneKeyWallet')
}

function openLedgerDrawer(tx: AdminLedgerTransaction) {
  currentLedger.value = tx
  showLedgerDrawer.value = true
}

function closeLedgerDrawer() {
  showLedgerDrawer.value = false
}

function handleLedgerPageChange(page: number) {
  ledgerPage.value = page
  void loadLedger()
}

function handleLedgerPageSizeChange(size: number) {
  ledgerPageSize.value = size
  ledgerPage.value = 1
  void loadLedger()
}

function handleOrderPageChange(page: number) {
  orderPage.value = page
  void loadOrders()
}

function handleOrderPageSizeChange(size: number) {
  orderPageSize.value = size
  orderPage.value = 1
  void loadOrders()
}


</script>
