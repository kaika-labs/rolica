<script>
  import Modal from './Modal.svelte'
  import { tr } from './lang.svelte.js'
  import { size } from './lib.js'
  import { act, store } from './store.svelte.js'

  /** Bring Rolica to its newest version: what that means, and how far it is. */
  let { onclose } = $props()
  let u = $derived(store.update ?? {})
  let g = $derived(u.progress)
  let busy = $derived(['wait', 'check', 'download', 'install'].includes(g?.stage))
  let asked = $state(false)
  store.news() // how many are at work now
  async function go() {
    asked = !!(await act('update.now', { again: !u.update }))
  }
  const stage = $derived(!busy ? '' : g.stage === 'download' ? (g.total ? tr`Fetching: ${size(g.done)} of ${size(g.total)}` : tr`Fetching`) : g.stage === 'install' ? tr`Rolica is being updated and will be back in a moment…` : tr`Looking for a new version`)
</script>

<Modal title={u.update ? tr`Update to ${u.newest}` : tr`Install Rolica again`} {onclose}>
  <p>{tr`Rolica closes for a moment and opens again by itself, and so does this window. Conversations, settings and sign-ins stay, and so does what you are writing.`}</p>
  {#if u.busy}<p class="mind">{tr`${u.busy} {0:task|tasks} at work will pause and then go on by {0:itself|themselves}.`}</p>{/if}
  <p class="soft">{tr`A copy of today's version and its data is kept. If the new one does not start, today's comes back by itself.`}</p>
  {#if asked && !busy && g?.stage === 'failed'}<p class="bad" role="alert">{g.error}</p>{/if}
  {#if busy}
    <div class="far" role="status"><span>{stage}</span><i><u style:width="{g.stage === 'install' ? 96 : g.total ? (92 * g.done) / g.total : 4}%"></u></i></div>
  {:else}
    <div class="row wrap end"><button class="btn quiet" onclick={onclose}>{tr`Later`}</button><button class="btn main" onclick={go}>{u.update ? tr`Update now` : tr`Install again`}</button></div>
  {/if}
</Modal>

<style>
  p { margin: 0; line-height: 1.55; }
  .mind { padding: 0.7rem 0.9rem; border-radius: 0.7rem; background: var(--lift); font-weight: 600; }
  .bad { color: var(--bad); font-weight: 600; overflow-wrap: anywhere; }
  .end { justify-content: flex-end; }
  .far { display: grid; gap: 0.5rem; font-weight: 500; }
  .far i { height: 0.45rem; border-radius: 0.3rem; background: var(--lift); overflow: hidden; }
  .far u { display: block; height: 100%; border-radius: inherit; background: var(--run); transition: width 0.4s var(--ease); }
</style>
