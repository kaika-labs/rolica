import { svelte } from '@sveltejs/vite-plugin-svelte'
import { defineConfig } from 'vite'

export default defineConfig({
  plugins: [svelte({
      // Still supported in Svelte 5; shorter than the replacements.
      onwarn: (w, handle) => ['class_directive_deprecated', 'const_tag_deprecated'].includes(w.code) || handle(w),
    })],
  build: { target: ["chrome123", "safari17.5", "firefox128"], assetsInlineLimit: 0 },
})
