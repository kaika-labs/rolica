<script>
  import { tr } from './lang.svelte.js'
  import { md } from './lib.js'
  /** `live`: still being written, so there is nothing to copy yet. */
  let { text, live = false } = $props()
  let html = $derived(md(text))
  /** What stands in a block of its own is there to be taken along. */
  const takeable = (n) => {
    html
    if (live) return
    for (const pre of n.querySelectorAll('pre')) {
      const b = document.createElement('button')
      b.type = 'button'
      b.className = 'take'
      b.textContent = tr`Copy`
      b.onclick = () => navigator.clipboard?.writeText(pre.querySelector('code')?.textContent ?? '').then(() => {
        b.textContent = tr`Copied`
        setTimeout(() => (b.textContent = tr`Copy`), 1400)
      }, () => {})
      const box = document.createElement('div')
      box.className = 'block'
      pre.replaceWith(box)
      box.append(pre, b)
    }
  }
</script>

{#key html}<div class="md" {@attach takeable}>{@html html}</div>{/key}

<style>
  .md :global(.block) { position: relative; }
  .md :global(.take) { position: absolute; top: 0.4rem; right: 0.4rem; min-height: 24px; padding: 0.1rem 0.6rem; border-radius: 0.45rem; border: 1px solid var(--line2); background: var(--panel); color: var(--soft); font-size: var(--tiny); font-weight: 500; opacity: 0; transition: opacity var(--fast), color var(--fast); }
  .md :global(.block:hover .take), .md :global(.take:focus-visible) { opacity: 1; }
  .md :global(.take:hover) { color: var(--text); }
  @media (hover: none) { .md :global(.take) { opacity: 1; } }
</style>
