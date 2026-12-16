<template>
  <Dialog
    :model-value="modelValue"
    :title="t('ui.advancedSettings')"
    :description="t('ui.cooldownsWarmPoolAndOtherAdvancedSettings')"
    size="3xl"
    @update:model-value="emit('update:modelValue', $event)"
  >
    <div class="max-h-[calc(100dvh-13rem)] space-y-5 overflow-y-auto overscroll-contain pr-1 sm:max-h-[min(72vh,42rem)] sm:space-y-6 sm:pr-2">
      <section class="space-y-4 rounded-2xl border border-border/60 bg-card/70 p-4 sm:p-5">
        <div class="space-y-1">
          <div class="flex flex-wrap items-center gap-2">
            <h3 class="text-sm font-semibold">
              {{ t('ui.cooldownsAndWarmPool') }}
            </h3>
            <span class="rounded-full bg-muted px-2 py-0.5 text-[11px] text-muted-foreground"> {{ t('ui.corePolicies') }} </span>
          </div>
          <p class="text-xs leading-5 text-muted-foreground">
            {{ t('ui.configureCooldownsAdaptiveWarmPoolsAndInvalidAccountCleanup') }}
          </p>
        </div>

        <div class="grid gap-3 lg:grid-cols-2">
          <div
            v-for="item in healthToggleCards"
            :key="item.key"
            class="flex flex-col gap-3 rounded-xl border border-border/60 bg-muted/30 p-4 sm:flex-row sm:items-start sm:justify-between lg:items-center"
          >
            <div class="min-w-0 flex-1 space-y-1">
              <div class="flex items-center gap-1.5">
                <span class="text-sm font-medium">{{ item.label }}</span>
                <TooltipProvider
                  :delay-duration="100"
                >
                  <Tooltip>
                    <TooltipTrigger as-child>
                      <button
                        type="button"
                        :title="item.description"
                        :aria-label="t('ui.valueHelpa3a0066', { value: item.label })"
                        class="hidden lg:inline-flex items-center justify-center rounded-sm p-0.5 text-muted-foreground transition-colors hover:bg-muted/60 hover:text-foreground"
                      >
                        <CircleHelp class="h-3.5 w-3.5" />
                      </button>
                    </TooltipTrigger>
                    <TooltipContent
                      side="top"
                      :side-offset="8"
                      class="max-w-xs px-3 py-2 text-xs leading-5"
                    >
                      {{ item.description }}
                    </TooltipContent>
                  </Tooltip>
                </TooltipProvider>
              </div>
              <p class="text-xs leading-5 text-muted-foreground lg:hidden">
                {{ item.description }}
              </p>
            </div>
            <Switch
              :model-value="getHealthToggleValue(item.key)"
              class="shrink-0"
              @update:model-value="(v: boolean) => updateHealthToggleValue(item.key, v)"
            />
          </div>
        </div>

        <div
          v-if="form.account_self_check_enabled"
          class="space-y-3 rounded-xl border border-dashed border-primary/25 bg-primary/5 p-4"
        >
          <div class="grid gap-3 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label> {{ t('ui.selfCheckInterval') }} <span class="text-xs text-muted-foreground">{{ t('ui.minutes') }}</span>
              </Label>
              <Input
                :model-value="form.account_self_check_interval_minutes ?? ''"
                type="number"
                min="1"
                max="1440"
                placeholder="60"
                @update:model-value="(v) => form.account_self_check_interval_minutes = parseNum(v)"
              />
            </div>
            <div class="space-y-1.5">
              <Label> {{ t('ui.selfCheckConcurrency') }} </Label>
              <Input
                :model-value="form.account_self_check_concurrency ?? ''"
                type="number"
                min="1"
                max="64"
                placeholder="4"
                @update:model-value="(v) => form.account_self_check_concurrency = parseNum(v)"
              />
            </div>
          </div>
        </div>

        <div
          class="grid gap-3 sm:grid-cols-2"
          :class="cooldownFieldLayout.desktopColumnsClass"
        >
          <div class="space-y-1.5">
            <Label> {{ t('ui.429Cooldown') }} <span class="text-xs text-muted-foreground">{{ t('ui.seconds') }}</span>
            </Label>
            <Input
              :model-value="form.rate_limit_cooldown_seconds ?? ''"
              type="number"
              min="10"
              max="3600"
              placeholder="300"
              @update:model-value="(v) => form.rate_limit_cooldown_seconds = parseNum(v)"
            />
          </div>
          <div class="space-y-1.5">
            <Label> {{ t('ui.529Cooldown') }} <span class="text-xs text-muted-foreground">{{ t('ui.seconds') }}</span>
            </Label>
            <Input
              :model-value="form.overload_cooldown_seconds ?? ''"
              type="number"
              min="5"
              max="600"
              placeholder="30"
              @update:model-value="(v) => form.overload_cooldown_seconds = parseNum(v)"
            />
          </div>
        </div>
      </section>

      <section class="space-y-4 rounded-2xl border border-border/60 bg-card/70 p-4 sm:p-5">
        <div class="space-y-1">
          <div class="flex flex-wrap items-center gap-2">
            <h3 class="text-sm font-semibold">
              {{ t('ui.batchActions') }}
            </h3>
            <span class="rounded-full bg-muted px-2 py-0.5 text-[11px] text-muted-foreground"> {{ t('ui.taskThroughput') }} </span>
          </div>
          <p class="text-xs leading-5 text-muted-foreground">
            {{ t('ui.controlParallelRequestsForOauthRefreshAdaptiveWarmPoolsAnd') }}
          </p>
        </div>

        <div class="grid gap-3 rounded-xl bg-muted/30 p-4 sm:grid-cols-2 xl:grid-cols-4">
          <div class="space-y-1.5">
            <Label> {{ t('ui.concurrency') }} </Label>
            <Input
              :model-value="form.batch_concurrency ?? ''"
              type="number"
              min="1"
              max="32"
              placeholder="8"
              @update:model-value="(v) => form.batch_concurrency = parseNum(v)"
            />
            <p class="text-[11px] leading-5 text-muted-foreground">
              {{ t('ui.leaveEmptyToUseDefaultsHigherValuesSpeedUpBulk') }}
            </p>
          </div>
          <div class="space-y-1.5">
            <Label> {{ t('ui.probeConcurrency') }} </Label>
            <Input
              :model-value="form.probe_concurrency ?? ''"
              type="number"
              min="1"
              max="64"
              placeholder="4"
              @update:model-value="(v) => form.probe_concurrency = parseNum(v)"
            />
          </div>
          <div class="space-y-1.5">
            <Label> {{ t('ui.scoringTopN') }} </Label>
            <Input
              :model-value="form.score_top_n ?? ''"
              type="number"
              min="1"
              max="4096"
              placeholder="128"
              @update:model-value="(v) => form.score_top_n = parseNum(v)"
            />
          </div>
          <div class="space-y-1.5">
            <Label> {{ t('ui.fallbackScan') }} </Label>
            <Input
              :model-value="form.score_fallback_scan_limit ?? ''"
              type="number"
              min="1"
              max="100000"
              placeholder="1024"
              @update:model-value="(v) => form.score_fallback_scan_limit = parseNum(v)"
            />
          </div>
        </div>
      </section>

      <section class="space-y-4 rounded-2xl border border-border/60 bg-card/70 p-4 sm:p-5">
        <div class="space-y-1">
          <div class="flex flex-wrap items-center gap-2">
            <h3 class="text-sm font-semibold">
              {{ t('ui.scoringRules') }}
            </h3>
            <span class="rounded-full bg-muted px-2 py-0.5 text-[11px] text-muted-foreground"> {{ t('ui.candidateOrdering') }} </span>
          </div>
          <p class="text-xs leading-5 text-muted-foreground">
            {{ t('ui.adjustTheWeightsOfProbeResultsHealthQuotaLatencyAnd') }}
          </p>
        </div>

        <div class="grid gap-3 lg:grid-cols-3">
          <div class="space-y-1.5">
            <Label>{{ t('ui.priorityWeight') }}</Label>
            <Input
              :model-value="form.score_weight_manual_priority ?? ''"
              type="number"
              min="0"
              max="1"
              step="0.01"
              placeholder="0.30"
              @update:model-value="(v) => form.score_weight_manual_priority = parseNum(v)"
            />
          </div>
          <div class="space-y-1.5">
            <Label>{{ t('ui.healthWeight') }}</Label>
            <Input
              :model-value="form.score_weight_health ?? ''"
              type="number"
              min="0"
              max="1"
              step="0.01"
              placeholder="0.20"
              @update:model-value="(v) => form.score_weight_health = parseNum(v)"
            />
          </div>
          <div class="space-y-1.5">
            <Label>{{ t('ui.probeFreshnessWeight') }}</Label>
            <Input
              :model-value="form.score_weight_probe_freshness ?? ''"
              type="number"
              min="0"
              max="1"
              step="0.01"
              placeholder="0.15"
              @update:model-value="(v) => form.score_weight_probe_freshness = parseNum(v)"
            />
          </div>
          <div class="space-y-1.5">
            <Label>{{ t('ui.remainingQuotaWeight') }}</Label>
            <Input
              :model-value="form.score_weight_quota_remaining ?? ''"
              type="number"
              min="0"
              max="1"
              step="0.01"
              placeholder="0.15"
              @update:model-value="(v) => form.score_weight_quota_remaining = parseNum(v)"
            />
          </div>
          <div class="space-y-1.5">
            <Label>{{ t('ui.latencyWeight') }}</Label>
            <Input
              :model-value="form.score_weight_latency ?? ''"
              type="number"
              min="0"
              max="1"
              step="0.01"
              placeholder="0.10"
              @update:model-value="(v) => form.score_weight_latency = parseNum(v)"
            />
          </div>
          <div class="space-y-1.5">
            <Label>{{ t('ui.costLruWeight') }}</Label>
            <Input
              :model-value="form.score_weight_cost_lru ?? ''"
              type="number"
              min="0"
              max="1"
              step="0.01"
              placeholder="0.10"
              @update:model-value="(v) => form.score_weight_cost_lru = parseNum(v)"
            />
          </div>
        </div>

        <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
          <div class="space-y-1.5">
            <Label> {{ t('ui.probeFreshnessTtl') }} <span class="text-xs text-muted-foreground">{{ t('ui.seconds') }}</span>
            </Label>
            <Input
              :model-value="form.probe_freshness_ttl_seconds ?? ''"
              type="number"
              min="1"
              max="604800"
              placeholder="1800"
              @update:model-value="(v) => form.probe_freshness_ttl_seconds = parseNum(v)"
            />
          </div>
          <div class="space-y-1.5">
            <Label>{{ t('ui.probeFailurePenalty') }}</Label>
            <Input
              :model-value="form.probe_failure_penalty ?? ''"
              type="number"
              min="0"
              max="1"
              step="0.01"
              placeholder="0.05"
              @update:model-value="(v) => form.probe_failure_penalty = parseNum(v)"
            />
          </div>
          <div class="space-y-1.5">
            <Label>{{ t('ui.requestFailurePenalty') }}</Label>
            <Input
              :model-value="form.request_failure_penalty ?? ''"
              type="number"
              min="0"
              max="1"
              step="0.001"
              placeholder="0.005"
              @update:model-value="(v) => form.request_failure_penalty = parseNum(v)"
            />
          </div>
          <div class="space-y-1.5">
            <Label>{{ t('ui.probeFailureCooldownThreshold') }}</Label>
            <Input
              :model-value="form.probe_failure_cooldown_threshold ?? ''"
              type="number"
              min="0"
              max="100"
              placeholder="3"
              @update:model-value="(v) => form.probe_failure_cooldown_threshold = parseNum(v)"
            />
          </div>
          <div class="space-y-1.5">
            <Label>{{ t('ui.unschedulableScoreCeiling') }}</Label>
            <Input
              :model-value="form.unschedulable_score_cap ?? ''"
              type="number"
              min="0"
              max="1"
              step="0.01"
              placeholder="0.05"
              @update:model-value="(v) => form.unschedulable_score_cap = parseNum(v)"
            />
          </div>
        </div>
      </section>

    </div>

    <template #footer>
      <Button
        variant="outline"
        class="min-w-[96px] flex-1 sm:flex-none"
        :disabled="loading"
        @click="emit('update:modelValue', false)"
      >
        {{ t('common.cancel') }}
      </Button>
      <Button
        class="min-w-[96px] flex-1 sm:flex-none"
        :disabled="loading"
        @click="handleSave"
      >
        {{ loading ? t('ui.saving') : t('ui.save') }}
      </Button>
    </template>
  </Dialog>
</template>

<script setup lang="ts">
import { useI18n } from '@/i18n'

import { ref, watch } from 'vue'
import { CircleHelp } from '@lucide/vue'
import { Dialog, Button, Input, Label, Switch, Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from '@/components/ui'
import { useToast } from '@/composables/useToast'
import { parseApiError } from '@/utils/errorParser'
import { getProvider, updateProvider } from '@/api/endpoints'
import { mergePoolAdvancedPatch } from '@/features/pool/utils/poolSchedulingDialog'
import {
  buildPoolCooldownFieldLayout,
  buildPoolHealthToggleCards,
  type PoolHealthToggleKey,
} from '@/features/pool/utils/poolAdvancedDialog'
import type {
  PoolAdvancedConfig,
  ProviderWithEndpointsSummary,
} from '@/api/endpoints/types/provider'

const props = defineProps<{
  modelValue: boolean
  providerId: string
  providerType?: string
  currentConfig: PoolAdvancedConfig | null
}>()

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  saved: [provider: ProviderWithEndpointsSummary]
}>()

const { t } = useI18n()

const { success, error: showError } = useToast()
const loading = ref(false)
let dialogRevision = 0

const healthToggleCards = buildPoolHealthToggleCards()
const cooldownFieldLayout = buildPoolCooldownFieldLayout()

const form = ref({
  rate_limit_cooldown_seconds: null as number | null | undefined,
  overload_cooldown_seconds: null as number | null | undefined,
  batch_concurrency: null as number | null | undefined,
  probe_concurrency: null as number | null | undefined,
  score_top_n: null as number | null | undefined,
  score_fallback_scan_limit: null as number | null | undefined,
  score_weight_manual_priority: null as number | null | undefined,
  score_weight_health: null as number | null | undefined,
  score_weight_probe_freshness: null as number | null | undefined,
  score_weight_quota_remaining: null as number | null | undefined,
  score_weight_latency: null as number | null | undefined,
  score_weight_cost_lru: null as number | null | undefined,
  probe_freshness_ttl_seconds: null as number | null | undefined,
  unschedulable_score_cap: null as number | null | undefined,
  probe_failure_penalty: null as number | null | undefined,
  request_failure_penalty: null as number | null | undefined,
  probe_failure_cooldown_threshold: null as number | null | undefined,
  probing_enabled: false,
  account_self_check_enabled: false,
  account_self_check_interval_minutes: null as number | null | undefined,
  account_self_check_concurrency: null as number | null | undefined,
  auto_remove_banned_keys: false,
  auto_remove_quota_exhausted_keys: false,
  ignore_exhausted_accounts: false,
})

function parseNum(v: string | number): number | undefined {
  if (v === '' || v === null || v === undefined) return undefined
  const n = Number(v)
  return Number.isNaN(n) ? undefined : n
}

function getHealthToggleValue(key: PoolHealthToggleKey): boolean {
  switch (key) {
    case 'probing_enabled':
      return form.value.probing_enabled
    case 'account_self_check_enabled':
      return form.value.account_self_check_enabled
    case 'auto_remove_banned_keys':
      return form.value.auto_remove_banned_keys
    case 'auto_remove_quota_exhausted_keys':
      return form.value.auto_remove_quota_exhausted_keys
    case 'ignore_exhausted_accounts':
      return form.value.ignore_exhausted_accounts
  }
}

function updateHealthToggleValue(key: PoolHealthToggleKey, value: boolean): void {
  switch (key) {
    case 'probing_enabled':
      form.value.probing_enabled = value
      return
    case 'account_self_check_enabled':
      form.value.account_self_check_enabled = value
      return
    case 'auto_remove_banned_keys':
      form.value.auto_remove_banned_keys = value
      return
    case 'auto_remove_quota_exhausted_keys':
      form.value.auto_remove_quota_exhausted_keys = value
      return
    case 'ignore_exhausted_accounts':
      form.value.ignore_exhausted_accounts = value
  }
}

watch([() => props.modelValue, () => props.providerId], ([open]) => {
  dialogRevision += 1
  loading.value = false
  if (!open) return

  const cfg = props.currentConfig
  const scoreRules = cfg?.score_rules
  const scoreWeights = scoreRules?.weights
  form.value = {
    rate_limit_cooldown_seconds: cfg?.rate_limit_cooldown_seconds ?? null,
    overload_cooldown_seconds: cfg?.overload_cooldown_seconds ?? null,
    batch_concurrency: cfg?.batch_concurrency ?? null,
    probe_concurrency: cfg?.probe_concurrency ?? null,
    score_top_n: cfg?.score_top_n ?? null,
    score_fallback_scan_limit: cfg?.score_fallback_scan_limit ?? null,
    score_weight_manual_priority: scoreWeights?.manual_priority ?? null,
    score_weight_health: scoreWeights?.health ?? null,
    score_weight_probe_freshness: scoreWeights?.probe_freshness ?? null,
    score_weight_quota_remaining: scoreWeights?.quota_remaining ?? null,
    score_weight_latency: scoreWeights?.latency ?? null,
    score_weight_cost_lru: scoreWeights?.cost_lru ?? null,
    probe_freshness_ttl_seconds: scoreRules?.probe_freshness_ttl_seconds ?? null,
    unschedulable_score_cap: scoreRules?.unschedulable_score_cap ?? null,
    probe_failure_penalty: scoreRules?.probe_failure_penalty ?? null,
    request_failure_penalty: scoreRules?.request_failure_penalty ?? null,
    probe_failure_cooldown_threshold: scoreRules?.probe_failure_cooldown_threshold ?? null,
    probing_enabled: cfg?.probing_enabled ?? false,
    account_self_check_enabled: cfg?.account_self_check_enabled ?? false,
    account_self_check_interval_minutes: cfg?.account_self_check_interval_minutes ?? null,
    account_self_check_concurrency: cfg?.account_self_check_concurrency ?? null,
    auto_remove_banned_keys: cfg?.auto_remove_banned_keys ?? false,
    auto_remove_quota_exhausted_keys: cfg?.auto_remove_quota_exhausted_keys ?? false,
    ignore_exhausted_accounts: cfg?.ignore_exhausted_accounts ?? false,
  }

})

async function handleSave() {
  const providerId = props.providerId
  const revision = dialogRevision
  loading.value = true
  try {
    const latestProvider = await getProvider(providerId)
    if (!props.modelValue || props.providerId !== providerId || dialogRevision !== revision) return
    const latestAdvanced = latestProvider.pool_advanced
    const existingPoolAdvanced = mergePoolAdvancedPatch(latestAdvanced, {})
    const latestScoreRules = typeof existingPoolAdvanced.score_rules === 'object'
      && existingPoolAdvanced.score_rules !== null
      ? existingPoolAdvanced.score_rules as Record<string, unknown>
      : {}
    const latestScoreWeights = typeof latestScoreRules.weights === 'object'
      && latestScoreRules.weights !== null
      ? latestScoreRules.weights as Record<string, unknown>
      : {}
    const scoreRules = {
      ...latestScoreRules,
      weights: {
        ...latestScoreWeights,
        manual_priority: form.value.score_weight_manual_priority ?? undefined,
        health: form.value.score_weight_health ?? undefined,
        probe_freshness: form.value.score_weight_probe_freshness ?? undefined,
        quota_remaining: form.value.score_weight_quota_remaining ?? undefined,
        latency: form.value.score_weight_latency ?? undefined,
        cost_lru: form.value.score_weight_cost_lru ?? undefined,
      },
      probe_freshness_ttl_seconds: form.value.probe_freshness_ttl_seconds ?? undefined,
      unschedulable_score_cap: form.value.unschedulable_score_cap ?? undefined,
      probe_failure_penalty: form.value.probe_failure_penalty ?? undefined,
      request_failure_penalty: form.value.request_failure_penalty ?? undefined,
      probe_failure_cooldown_threshold: form.value.probe_failure_cooldown_threshold ?? undefined,
    }
    // 合并已有配置（保留 scheduling_presets 等不在此对话框编辑的字段）
    const poolAdvanced = mergePoolAdvancedPatch(existingPoolAdvanced, {
      rate_limit_cooldown_seconds: form.value.rate_limit_cooldown_seconds ?? undefined,
      overload_cooldown_seconds: form.value.overload_cooldown_seconds ?? undefined,
      batch_concurrency: form.value.batch_concurrency ?? undefined,
      probe_concurrency: form.value.probe_concurrency ?? undefined,
      score_top_n: form.value.score_top_n ?? undefined,
      score_fallback_scan_limit: form.value.score_fallback_scan_limit ?? undefined,
      score_rules: scoreRules,
      probing_enabled: form.value.probing_enabled,
      account_self_check_enabled: form.value.account_self_check_enabled,
      account_self_check_interval_minutes: form.value.account_self_check_enabled
        ? (form.value.account_self_check_interval_minutes ?? undefined)
        : undefined,
      account_self_check_concurrency: form.value.account_self_check_enabled
        ? (form.value.account_self_check_concurrency ?? undefined)
        : undefined,
      auto_remove_banned_keys: form.value.auto_remove_banned_keys,
      auto_remove_quota_exhausted_keys: form.value.auto_remove_quota_exhausted_keys,
      ignore_exhausted_accounts: form.value.ignore_exhausted_accounts,
    })

    const payload: Parameters<typeof updateProvider>[1] = {
      pool_advanced: poolAdvanced as PoolAdvancedConfig,
    }
    const updatedProvider = await updateProvider(providerId, payload)
    if (!props.modelValue || props.providerId !== providerId || dialogRevision !== revision) return
    success(t('ui.advancedSettingsSaved'))
    emit('saved', updatedProvider)
    emit('update:modelValue', false)
  } catch (err) {
    showError(parseApiError(err))
  } finally {
    if (dialogRevision === revision) {
      loading.value = false
    }
  }
}

</script>
