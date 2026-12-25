<script>
  import Icon from './Icon.svelte'
  import Md from './Md.svelte'
  import { tr } from './lang.svelte.js'
  import { said } from './said.svelte.js'
  import { store } from './store.svelte.js'

  /** One text or several of the same block; `show` draws them, otherwise it is Markdown. */
  let { text, show } = $props()
  let all = $derived([text].flat().map((t) => t ?? ''))
  let able = $derived(all.some((t) => said.english(t)))
  /** What was chosen for this block; until then the setting decides. */
  let own = $state(null)
  let on = $derived(able && (own ?? !!store.setting('auto_translate')))
  let wait = $derived(on && all.some((t) => said.busy[t]))
  let out = $derived(on ? all.map((t) => said.known[t] ?? t) : all)
  $effect(() => {
    if (on) said.ask(all)
  })
  function flip() {
    // Asking again also tries again what failed before.
    if (!on) said.forget(all.filter((t) => said.known[t] === t))
    own = !on
  }
</script>

<div class="said" class:able>
  {#if able}<button type="button" class:on class:wait aria-pressed={on} onclick={flip} title={on ? tr`Show the original` : tr`Translate`} aria-label={on ? tr`Show the original` : tr`Translate`}><Icon name="translator" size={17} /></button>{/if}
  {#if show}{@render show(out)}{:else}<Md text={out[0]} />{/if}
</div>

<style>
  .said { min-width: 0; }
  button { float: right; margin: 0 0 0.3rem 0.6rem; width: 2rem; height: 2rem; border-radius: 0.6rem; display: grid; place-items: center; color: var(--dim); transition: background 0.15s, color 0.15s; }
  button:hover { background: var(--raise); color: var(--text); }
  .on { color: var(--run); background: var(--run-soft); }
  .wait { animation: wait 1.1s ease-in-out infinite; }
  @keyframes wait { 50% { opacity: 0.35; } }
</style>
