<script>
  import Modal from './Modal.svelte'
  import Sure from './Sure.svelte'
  import { tr } from './lang.svelte.js'
  import { size } from './lib.js'
  import { get, store } from './store.svelte.js'

  /** Take Rolica off this computer, with its data or without. */
  let { onclose } = $props()
  let all = $state.raw(null)
  let error = $state('')
  let data = $state('keep')
  let busy = $state(false)
  get('uninstall.look').then((r) => (all = r), (e) => (error = e.message))
  async function go() {
    busy = true
    error = ''
    try {
      await get('uninstall.now', { data, sure: data === 'delete' })
      store.leaving = data
    } catch (e) {
      error = e.message
    }
    busy = false
  }
</script>

<Modal title={tr`Uninstall Rolica`} {onclose} width="38rem">
  {#if all}
    {#each [[tr`Results that you have not taken yet`, all.results], [tr`Work that is not finished`, all.open]] as [title, list]}
      {#if list.length}<div class="mind"><b>{title}</b><ul>{#each list as m (m.id)}<li>{m.title} <span class="soft">· {m.project}</span></li>{/each}</ul></div>{/if}
    {/each}
    <fieldset>
      <legend>{tr`What should happen to your data?`}</legend>
      <label class:on={data === 'keep'}><input type="radio" name="data" value="keep" bind:group={data} /><span><b>{tr`Keep my data`} <small class="soft num">{size(all.data_bytes)}</small></b>
        <small>{tr`Conversations, settings, sign-ins and undo stay on this computer. Install Rolica again and go on where you left off.`}</small></span></label>
      <label class:on={data === 'delete'}><input type="radio" name="data" value="delete" bind:group={data} /><span><b>{tr`Delete everything of Rolica`} <small class="soft num">{size(all.data_bytes + all.program_bytes)}</small></b>
        <small>{tr`Conversations, settings, sign-ins, undo, backups and the assistants that Rolica fetched are gone for good.`}</small></span></label>
    </fieldset>
    <p class="soft">{tr`Your projects, the folder Rolica with your files, and the assistants' own sign-ins are never touched.`}</p>
    {#if all.branches.length}<div class="soft"><p>{tr`This work is not part of your projects yet. It stays in their history under these names:`}</p><ul>{#each all.branches as b}<li><b>{b.project}</b>: <code>{b.branch}</code></li>{/each}</ul></div>{/if}
  {:else if !error}<p class="soft">{tr`Looking at what there is…`}</p>{/if}
  {#if error}<p class="bad" role="alert">{error}</p>{/if}
  <div class="row wrap end">
    <button class="btn quiet" onclick={onclose}>{tr`Cancel`}</button>
    {#if data === 'delete'}<Sure cls="btn danger" disabled={!all || busy} onsure={go} ask={tr`Press again: everything will be deleted`}>{tr`Uninstall and delete everything`}</Sure>
    {:else}<button class="btn main" disabled={!all || busy} onclick={go}>{tr`Uninstall`}</button>{/if}
  </div>
</Modal>

<style>
  p { margin: 0; line-height: 1.55; }
  ul { margin: 0.3rem 0 0; padding-left: 1.2rem; max-height: 9rem; overflow-y: auto; }
  .mind { padding: 0.7rem 0.9rem; border-radius: 0.7rem; background: var(--lift); }
  b { font-weight: 600; }
  fieldset { border: 0; margin: 0; padding: 0; display: grid; gap: 0.6rem; }
  legend { font-weight: 600; padding: 0 0 0.6rem; }
  label { display: grid; grid-template-columns: 1.3rem 1fr; gap: 0.8rem; align-items: start; padding: 0.85rem 1rem; border: 1px solid var(--line2); border-radius: 0.8rem; cursor: pointer; }
  label.on { border-color: var(--run); background: var(--lift); }
  label span { display: grid; gap: 0.25rem; }
  input { width: 1.2rem; height: 1.2rem; margin: 0.15rem 0 0; accent-color: var(--run); }
  small { font-size: 0.9rem; font-weight: 400; line-height: 1.5; }
  .bad { color: var(--bad); font-weight: 600; overflow-wrap: anywhere; }
  .end { justify-content: flex-end; }
</style>
