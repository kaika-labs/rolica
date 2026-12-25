<script>
  import Icon from './Icon.svelte'
  import Modal from './Modal.svelte'
  import { tr } from './lang.svelte.js'
  import { act, get, store } from './store.svelte.js'

  let { onclose } = $props()
  let mode = $state('new')
  let name = $state('')
  let git = $state(false)
  let at = $state.raw(null)
  let busy = $state(false)
  let error = $state('')

  async function look(path) {
    error = ''
    try {
      at = await get('files.list', path ? { path } : {})
    } catch (e) {
      error = e.message
    }
  }
  $effect(() => {
    if (mode === 'old' && !at) look()
  })
  async function done(p) {
    busy = false
    if (!p) return
    store.project = { ...store.project, [p.id]: p }
    store.openProject(p.id)
    onclose()
  }
  async function make(e) {
    e.preventDefault()
    busy = true
    done(await act('project.new', { name: name.trim(), git }))
  }
  async function add() {
    busy = true
    done(await act('project.add', { path: at.path }))
  }
  const join = (d) => (at.path.endsWith(at.sep) ? at.path + d : at.path + at.sep + d)
  const focus = (n) => n.focus()
</script>

<Modal title={tr`Add a project`} {onclose} width="38rem">
  <div class="tabs" role="tablist">
    <button role="tab" aria-selected={mode === 'new'} class:on={mode === 'new'} onclick={() => (mode = 'new')}><Icon name="plus" size={18} />{tr`Create new`}</button>
    <button role="tab" aria-selected={mode === 'old'} class:on={mode === 'old'} onclick={() => (mode = 'old')}><Icon name="folder" size={18} />{tr`Choose a folder you have`}</button>
  </div>
  {#if mode === 'new'}
    <form class="stack" onsubmit={make}>
      <label class="f">{tr`What is the project called?`}<input class="field" bind:value={name} {@attach focus} placeholder={tr`For example: Wedding, First quarter report, Shop website`} autocomplete="off" /></label>
      <p class="hint">{tr`Rolica makes a folder of that name and puts all results there:`} <b>{store.meta.new_home.replace(store.meta.home, tr`Personal folder`)}</b></p>
      <label class="switch"><input type="checkbox" bind:checked={git} /><span>{tr`This is a software project`}<br /><small class="hint">{tr`Managed with Git. If you are not sure, leave it off.`}</small></span></label>
      <button class="btn main big" disabled={busy || !name.trim()}>{tr`Create project`}</button>
    </form>
  {:else if at}
    <div class="where">
      <button class="btn small quiet" disabled={!at.parent} onclick={() => look(at.parent)}><Icon name="up" size={16} />{tr`Up`}</button>
      <code class="cut grow" title={at.path}>{at.path}</code>
    </div>
    <div class="list">
      {#each at.folders as d}<button onclick={() => look(join(d))}><Icon name="folder" size={19} /><span class="cut">{d}</span><Icon name="chevron" size={15} /></button>
      {:else}<p class="dim">{tr`There are no folders inside.`}</p>{/each}
    </div>
    {#if error}<p style:color="var(--bad)">{error}</p>{/if}
    <p class="hint">{tr`The team works on a copy. Your folder only changes when you take a result.${at.git ? tr` This folder uses Git.` : ''}`}</p>
    <button class="btn main big" disabled={busy} onclick={add}>{tr`Use the folder “${at.path.split(at.sep).filter(Boolean).at(-1) ?? at.path}”`}</button>
  {:else}<p class="dim">{error || tr`Opening…`}</p>{/if}
</Modal>

<style>
  .tabs { display: grid; grid-template-columns: 1fr 1fr; gap: 0.5rem; }
  .tabs button { display: flex; gap: 0.6rem; align-items: center; justify-content: center; padding: 0.75rem; border: 1px solid var(--line2); border-radius: 0.8rem; font-weight: 600; color: var(--soft); }
  .tabs .on { border-color: var(--you); background: var(--you-soft); color: var(--text); }
  .where { display: flex; align-items: center; gap: 0.6rem; }
  .list { border: 1px solid var(--line); border-radius: 0.8rem; max-height: 19rem; overflow-y: auto; padding: 0.35rem; }
  .list button { display: flex; align-items: center; gap: 0.7rem; width: 100%; padding: 0.5rem 0.6rem; border-radius: 0.5rem; }
  .list button:hover { background: var(--raise); }
  .list .cut { flex: 1; }
  .list p { padding: 0.8rem; }
</style>
