import { defineConfig, loadEnv } from 'vite'
import vue from '@vitejs/plugin-vue'
import tailwindcss from '@tailwindcss/vite'
import path from 'path'
import { execSync } from 'child_process'
import { startupHtmlPlugin } from './plugins/startup-html-plugin.ts'
import { sharedResolve } from './vite.shared.ts'

function normalizeVersion(version: string): string {
  const trimmed = version.trim()
  // 空版本号视为无版本信息，交由调用方回退到默认版本。
  if (!trimmed) {
    return ''
  }
  return trimmed.startsWith('v') || trimmed.startsWith('V') ? trimmed.slice(1) : trimmed
}

function getGitVersion(): string {
  const envVersion = process.env.AETHER_BUILD_VERSION || process.env.AETHER_VERSION
  if (envVersion?.trim()) {
    const version = normalizeVersion(envVersion)
    if (version) {
      return version
    }
  }

  try {
    const version = normalizeVersion(execSync('git describe --tags --match "v[0-9]*" --always --dirty').toString())
    return version || '0.0.0.dev0'
  } catch {
    return '0.0.0.dev0'
  }
}

// https://vite.dev/config/
export default defineConfig(({ mode }) => {
  const rootEnv = loadEnv(mode, path.resolve(import.meta.dirname, '..'), '')
  const appEnv = loadEnv(mode, import.meta.dirname, '')
  const demoBuild =
    process.env.GITHUB_PAGES === 'true' ||
    process.env.VITE_DEMO_MODE === 'true' ||
    appEnv.VITE_DEMO_MODE === 'true'
  const appPort = rootEnv.APP_PORT || process.env.APP_PORT || '8084'
  const gatewayTarget = `http://127.0.0.1:${appPort}`

  return {
    // GitHub Pages 部署时使用仓库名作为 base
    base: process.env.GITHUB_PAGES === 'true' ? '/Aether/' : '/',
    plugins: [startupHtmlPlugin(), tailwindcss(), vue()],
    define: {
      __APP_VERSION__: JSON.stringify(getGitVersion()),
      __AETHER_DEMO__: JSON.stringify(demoBuild),
    },
    resolve: sharedResolve,
    build: {
      rolldownOptions: {
        output: {
          // 生产构建压缩并去掉 console/debugger；开发构建保持可读输出。
          minify: mode === 'production'
            ? { compress: { dropConsole: true, dropDebugger: true } }
            : false,
          // 第三方依赖固定分块，避免内容变化时产生随机的 esm-* 命名使长期缓存失效。
          manualChunks(id: string) {
            if (!id.includes('node_modules')) return undefined
            if (id.includes('chart.js')) return 'chart-vendor'
            if (id.includes('reka-ui') || id.includes('@lucide/vue')) return 'ui-vendor'
            if (id.includes('axios') || id.includes('marked') || id.includes('dompurify')) return 'utils-vendor'
            if (id.includes('/vue/') || id.includes('vue-router') || id.includes('/pinia/')) return 'vue-vendor'
            if (id.includes('pinyin-pro')) return 'pinyin-vendor'
            if (id.includes('date-fns')) return 'date-vendor'
            if (id.includes('highlight.js')) return 'highlight-vendor'
            return undefined
          },
        },
      },
    },
    server: {
      port: 5173,
      proxy: {
        // 只代理真正的 API 路径；目标端口由根目录 APP_PORT 控制
        '/api/': {
          target: gatewayTarget,
          changeOrigin: true,
          secure: false,
          ws: true,
        },
        '/v1/': {
          target: gatewayTarget,
          changeOrigin: true,
          secure: false,
        },
        '/health': {
          target: gatewayTarget,
          changeOrigin: true,
          secure: false,
        },
        '/_gateway/': {
          target: gatewayTarget,
          changeOrigin: true,
          secure: false,
        },
      },
    },
    preview: {
      port: 5173,
    },
  }
})
