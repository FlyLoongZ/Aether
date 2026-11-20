/// <reference types="vite/client" />

declare const __APP_VERSION__: string
declare const __AETHER_DEMO__: boolean

interface Window {
  __aetherShowUpdateDialog?: () => void
  __aetherMockVersionStatus?: (hasUpdate?: boolean) => void
}
