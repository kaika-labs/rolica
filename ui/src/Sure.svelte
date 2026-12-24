<script>
  import { tr } from './lang.svelte.js'
  /** A button for something that cannot simply be undone: it asks once more in its own place. */
  let { onsure, ask = tr`Press again to be sure`, cls = 'btn quiet danger', disabled = false, title = undefined, children } = $props()
  let sure = $state(false)
</script>

<button class={cls} class:sure {disabled} {title} onclick={() => (sure ? ((sure = false), onsure()) : (sure = true))} onblur={() => (sure = false)}>
  {#if sure}{ask}{:else}{@render children()}{/if}
</button>
