<script>
  import Sure from './Sure.svelte'
  import Icon from './Icon.svelte'
  import { tr } from './lang.svelte.js'
  import { clock } from './lib.js'
  import { act } from './store.svelte.js'

  /** How something was installed when it worked. */
  let { recipe: r, open = false, onforget = null } = $props()
  async function forget() {
    if (await act('store.forget', { id: r.id })) onforget()
  }
</script>

<details {open}>
  <summary>{tr`The steps that worked`}{r.at ? ` (${clock(r.at)})` : ''}</summary>
  <ol>{#each r.steps as s}<li>{s}</li>{/each}</ol>
  {#if r.trouble?.length}<p>{tr`What went wrong on the way:`}</p><ul>{#each r.trouble as t}<li>{t}</li>{/each}</ul>{/if}
  {#if onforget}<Sure onsure={forget} ask={tr`Press again to forget it`}><Icon name="trash" size={15} />{tr`Forget this`}</Sure>{/if}
</details>

<style>
  details { font-size: 0.94rem; color: var(--soft); overflow-wrap: anywhere; min-width: 0; }
  summary { cursor: pointer; }
  ol, ul { margin: 0.5rem 0; padding-left: 1.4rem; display: grid; gap: 0.3rem; }
</style>
