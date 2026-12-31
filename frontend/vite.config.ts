import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import { fileURLToPath } from 'node:url'
import { markLevel, marks } from 'dowel-ui/marks'
import { splashPage } from 'dowel-ui/vite'
import { CHUNK_LIMIT_KB, chunkCeiling } from './tools/chunk-ceiling.ts'
import { precompress } from './tools/precompress.ts'
import words from './src/splash.json' with { type: 'json' }

/** The product, by its name in the line: whose colours and whose mark. */
const PRODUCT = 'kasl-server'

// The built app is embedded in the server binary (ADR 0012), so `base` stays
// relative-free and `dist` is what `rust-embed` picks up.
export default defineConfig({
  // The ceiling turns Vite's warning about a large script into a failed build;
  // the last one stores the text files compressed beside themselves.
  plugins: [react(), tailwindcss(), splashPage({ product: PRODUCT, words }), chunkCeiling(), precompress()],
  build: { chunkSizeWarningLimit: CHUNK_LIMIT_KB },
  // The splash's mark, at the size it is drawn. One mark: the module holds the
  // whole line's, forty kilobytes of them.
  define: { __SPLASH_MARK__: JSON.stringify(marks[PRODUCT][markLevel(56)]) },
  // No version is injected here on purpose: the product's version is the
  // server's, and the UI asks `/health` for it (ADR 0012).
  resolve: {
    alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) },
  },
  server: {
    port: 5173,
    strictPort: true,
    // In development the SPA is served by Vite and the API by the server, so
    // the browser sees one origin and the session cookie behaves as it will in
    // production. Without this, every request would be cross-origin and the
    // cookie would silently not be sent.
    proxy: {
      '/api': { target: 'http://127.0.0.1:8080', changeOrigin: false },
    },
  },
})
