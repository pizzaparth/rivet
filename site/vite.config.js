import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

export default defineConfig({
  // Relative paths, so the build works from any folder or subdomain.
  base: './',
  plugins: [react()],
  build: { chunkSizeWarningLimit: 1100 },
})
