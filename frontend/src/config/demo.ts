import { translate } from '@/i18n'

// Demo 账号配置。只在 demo 构建里被动态加载，生产包不包含这段凭据。
export const DEMO_ACCOUNTS = {
  admin: {
    email: 'admin@demo.aether.io',
    password: 'demo123',
    hint: '管理员账号'
  },
  user: {
    email: 'user@demo.aether.io',
    password: 'demo123',
    get hint() { return translate('ui.user') }
  }
} as const
