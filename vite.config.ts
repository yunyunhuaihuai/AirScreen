import { defineConfig } from 'vite'
import tailwind from '@tailwindcss/vite'
export default defineConfig({
  plugins: [tailwind()],
  server: { host: '127.0.0.1', port: 5173, strictPort: true },
  build: {
    target: 'es2022',
    rollupOptions: {
      onwarn(warn, forward) {
        if (warn.code !== 'MODULE_LEVEL_DIRECTIVE') forward(warn)
      },
    },
  },
})
