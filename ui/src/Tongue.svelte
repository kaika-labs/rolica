<script>
  import Icon from './Icon.svelte'
  import { lang, tr } from './lang.svelte.js'
  import { act } from './store.svelte.js'
</script>

<label class="tongue"><Icon name="translator" size={18} />
  <select class="field" aria-label={tr`Language`} value={lang.code} onchange={(e) => act('settings.set', { key: 'language', value: e.target.value })}>
    {#each lang.all as [code, name]}<option value={code} lang={code}>{name}</option>{/each}
  </select>
</label>

<style>
  .tongue { min-width: 0; max-width: 100%; display: inline-flex; align-items: center; gap: 0.6rem; color: var(--soft); }
  select { min-width: 0; width: 12rem; }
</style>
