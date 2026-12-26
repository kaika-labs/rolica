<script>
  import Icon from './Icon.svelte'
  import { tr } from './lang.svelte.js'
  /** Copies a text, and says for a moment that it did. */
  let { text } = $props()
  let done = $state(false)
  let wait
  async function copy() {
    await navigator.clipboard?.writeText(text).then(() => (done = true), () => {})
    clearTimeout(wait)
    wait = setTimeout(() => (done = false), 1400)
  }
</script>

<button class:done onclick={copy} aria-label={done ? tr`Copied` : tr`Copy`} title={done ? tr`Copied` : tr`Copy`}><Icon name={done ? 'check' : 'copy'} size={15} /></button>

<style>
  button { width: 1.8rem; height: 1.8rem; border-radius: 0.45rem; display: grid; place-items: center; color: var(--dim); transition: background var(--fast), color var(--fast); }
  button:hover { background: var(--raise); color: var(--text); }
  .done { color: var(--ok); }
</style>
