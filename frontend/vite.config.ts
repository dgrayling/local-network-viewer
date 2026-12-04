import { execSync } from 'node:child_process'
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

// The commit this build came from, logged to the console on load.
function git(args: string): string {
  try {
    return execSync(`git ${args}`, { stdio: ['ignore', 'pipe', 'ignore'] }).toString().trim() || 'unknown'
  } catch {
    return 'unknown'
  }
}

const backend = process.env.NETVIEWER_BACKEND ?? '127.0.0.1:8787'

export default defineConfig({
  define: {
    __BUILD_COMMIT__: JSON.stringify(git('rev-parse --short HEAD')),
    __BUILD_SUBJECT__: JSON.stringify(git('log -1 --pretty=%s')),
  },
  plugins: [react()],
  build: { chunkSizeWarningLimit: 900 },
  server: {
    proxy: {
      '/api': `http://${backend}`,
      '/ws': { target: `ws://${backend}`, ws: true },
    },
  },
})
