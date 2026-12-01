import { defineConfig } from 'vite'

export default defineConfig({
  server: {
    host: '0.0.0.0',
    port: 3847,
    strictPort: true,
  },
  build: {
    target: 'es2022',
  },
})
