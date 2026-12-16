import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, nextTick, reactive, type App } from 'vue'

const mocks = vi.hoisted(() => ({ wallet: vi.fn(), order: vi.fn(), transaction: vi.fn(), ledger: vi.fn(), orders: vi.fn(), wallets: vi.fn(), error: vi.fn() }))
const query = reactive<Record<string, string>>({})
vi.mock('vue-router', () => ({ useRoute: () => ({ query }) }))
vi.mock('@/api/admin-wallets', () => ({ adminWalletApi: {
  getWalletDetail: mocks.wallet, getTransactionDetail: mocks.transaction,
  listLedger: mocks.ledger, listAllWallets: mocks.wallets,
} }))
vi.mock('@/api/admin-payments', () => ({ adminPaymentsApi: { getOrder: mocks.order, listOrders: mocks.orders } }))
vi.mock('@/composables/useToast', () => ({ useToast: () => ({ success: vi.fn(), error: mocks.error }) }))
vi.mock('@/components/common', async () => { const { defineComponent, h } = await import('vue'); return { EmptyState: defineComponent({ setup: () => () => h('div') }) } })
import WalletsManagement from '@/views/admin/WalletsManagement.vue'

let app: App | null = null
let root: HTMLElement
async function settle() { for (let i = 0; i < 15; i++) { await Promise.resolve(); await nextTick() } }
function routeTo(values: Record<string, string>) { for (const key of Object.keys(query)) delete query[key]; Object.assign(query, values) }
async function mount() { root = document.createElement('div'); document.body.appendChild(root); app = createApp(WalletsManagement); app.mount(root); await settle() }
function deferred() { let resolve!: (value: unknown) => void; const promise = new Promise(done => { resolve = done }); return { promise, resolve } }
beforeEach(() => {
  vi.resetAllMocks()
  routeTo({})
  mocks.ledger.mockResolvedValue({ items: [], total: 500 })
  mocks.orders.mockResolvedValue({ items: [], total: 500 })
  mocks.wallets.mockResolvedValue([])
})
afterEach(async () => {
  app?.unmount(); app = null; root?.remove()
  // 抽屉的离场动画经过两个 animation frame；等待本例的 Teleport 收尾，避免点击上一例的离场按钮。
  await new Promise(resolve => setTimeout(resolve, 60))
})

describe('wallet record locations', () => {
  it('shows a readonly order beyond the list page', async () => {
    routeTo({ tab: 'orders', order_id: 'order-499' })
    mocks.order.mockResolvedValue({ order: { id: 'order-499', order_no: 'PO-499', amount_usd: 9, refunded_amount_usd: 0, status: 'credited' } })
    await mount()
    expect(mocks.order).toHaveBeenCalledExactlyOnceWith('order-499')
    expect(document.body.textContent).toContain('PO-499')
    expect(document.body.textContent).not.toContain('确认到账')
  })
  it('maps wallets alias to existing ledger and displays real balances separately from global results', async () => {
    routeTo({ tab: 'wallets', wallet_id: 'wallet-499' })
    mocks.wallet.mockResolvedValue({ id: 'wallet-499', owner_type: 'user', owner_name: 'inviter', recharge_balance: 21, gift_balance: 4, status: 'active' })
    await mount()
    expect(mocks.wallet).toHaveBeenCalledExactlyOnceWith('wallet-499', expect.any(AbortSignal))
    expect(mocks.ledger).toHaveBeenCalled()
    expect(document.body.textContent).toContain('inviter')
    expect(document.body.textContent).toContain('下方仍为全局列表')
    expect(document.body.textContent).toContain('$21.00')
  })
  it('reads an exact transaction instead of scanning the first ledger page', async () => {
    routeTo({ tab: 'ledger', wallet_id: 'wallet-1', transaction_id: 'tx-499' })
    mocks.transaction.mockResolvedValue({ transaction: { id: 'tx-499', wallet_id: 'wallet-1', owner_type: 'user', owner_name: 'inviter', category: 'gift', reason_code: 'gift_initial', amount: 4, balance_before: 0, balance_after: 4, recharge_balance_before: 0, recharge_balance_after: 0, gift_balance_before: 0, gift_balance_after: 4, created_at: '2026-10-09T00:00:00Z' } })
    await mount()
    expect(mocks.transaction).toHaveBeenCalledExactlyOnceWith('wallet-1', 'tx-499', expect.any(AbortSignal))
    expect(document.body.textContent).toContain('交易ID')
    expect(document.body.textContent).toContain('tx-499')
  })
  it('retains a copyable target ID when access is denied or the target was deleted', async () => {
    routeTo({ tab: 'orders', order_id: 'deleted-order' })
    mocks.order.mockRejectedValue({ response: { status: 404, data: { detail: '订单记录不存在' } } })
    await mount()
    expect(document.querySelector('[role="alert"]')?.textContent).toContain('订单记录不存在')
    expect(document.body.textContent).toContain('deleted-order')
    expect(document.body.textContent).toContain('复制 ID')
  })
  it('aborts locating when the page is unmounted', async () => {
    const late = deferred(); mocks.order.mockReturnValue(late.promise)
    routeTo({ tab: 'orders', order_id: 'A' }); await mount()
    app!.unmount(); app = null; root.remove()
    expect((mocks.order.mock.calls[0]![0] as string)).toBe('A')
    late.resolve({ order: { id: 'A', order_no: 'PO-A', amount_usd: 1, refunded_amount_usd: 0, status: 'credited' } }); await settle()
    expect(document.body.textContent).not.toContain('PO-A')
  })
})
