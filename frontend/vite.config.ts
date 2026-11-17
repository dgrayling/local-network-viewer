import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

const backend = process.env.NETVIEWER_BACKEND ?? '127.0.0.1:8787'

export default defineConfig({
  plugins: [react()],
  build: { chunkSizeWarningLimit: 900 },
  server: {
    proxy: {
      '/api': `http://${backend}`,
      '/ws': { target: `ws://${backend}`, ws: true },
    },
  },
})
