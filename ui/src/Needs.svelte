<script>
  import { tr } from './lang.svelte.js'
  /** Keys and settings that something from the store asks for. */
  let { needs, values = $bindable({}), had = [] } = $props()
</script>

{#each needs as n (n.name)}
  <label class="f">{n.about || n.name}{n.required ? '' : tr` (optional)`}
    <input class="field" type={n.secret ? 'password' : 'text'} autocomplete="off" bind:value={values[n.name]} placeholder={had.includes(n.name) ? tr`Is set; leave empty to keep it` : n.default || n.name} />
  </label>
{/each}
