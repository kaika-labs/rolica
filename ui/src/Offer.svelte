<script>
  import Icon from './Icon.svelte'
  import Said from './Said.svelte'
  import Needs from './Needs.svelte'
  import { tr } from './lang.svelte.js'
  import { KIND } from './lib.js'
  import { act } from './store.svelte.js'

  /** Something the leader suggests and only the user may decide. */
  let { proposal: p } = $props()
  let busy = $state(false)
  let values = $state({})
  const WHAT = { update_role: tr`Give this role more rights?`, app_context: tr`Add a rule for the whole team?`, install: tr`Install this tool?`, hook: tr`Add this automatic action?` }
  let found = $derived.by(() => {
    if (p.kind !== 'install') return null
    try {
      return JSON.parse(p.body)
    } catch {
      return null
    }
  })
  async function decide(accept) {
    busy = true
    await act(accept ? 'proposal.accept' : 'proposal.decline', { id: p.id, values: Object.entries(values).filter(([, v]) => v).map(([k, v]) => `${k}=${v}`) })
    busy = false
  }
</script>

<article class="card">
  <div><small>{WHAT[p.kind] ?? tr`Suggestion from the leader`}</small>{#if !found}<b>{p.title}</b>{/if}</div>
  <p>{p.reason}</p>
  {#if found}
    {#each found.offers as o}
      <div class="it"><Icon name={KIND[o.what][2]} size={18} /><div class="grow"><b>{o.name}</b> <span class="dim">{KIND[o.what][0].toLowerCase()}</span><Said text={o.about}>{#snippet show([t])}<p class="soft">{t}</p>{/snippet}</Said>{#each o.warns ?? [] as w}<p class="small dim">{w}</p>{/each}{#if o.runs.length}<details open={o.runs.length < 7}><summary>{tr`What it will run`}</summary>{#each o.runs as r}<code>{r}</code>{/each}</details>{/if}<Needs needs={o.needs} bind:values /></div></div>
    {/each}
    {#if found.source.startsWith('{')}<details><summary>{tr`Configuration written by the leader`}</summary><pre>{found.source}</pre></details>{:else}<p class="small dim">{tr`Source: ${found.source}`}</p>{/if}
  {:else if p.kind === 'app_context'}<Said text={p.body} />
  {:else}<details><summary>{tr`Show all of it`}</summary><pre>{p.body}</pre></details>{/if}
  {#if found}<p class="small dim">{tr`Right after installing, Rolica starts it once to see whether it works.`}</p>{/if}
  <div class="row"><button class="btn main" disabled={busy} onclick={() => decide(true)}>{busy ? tr`Working…` : tr`Agree`}</button><button class="btn quiet" disabled={busy} onclick={() => decide(false)}>{tr`No`}</button></div>
</article>

<style>
  .card { padding: 1rem 1.1rem; display: grid; gap: 0.8rem; min-width: 0; overflow-wrap: anywhere; border-color: var(--you); background: var(--you-soft); animation: rise 0.35s var(--ease) backwards; }
  b { font-weight: 600; }
  small { display: block; color: var(--you-text); font-weight: 600; font-size: var(--tiny); }
  .it { display: flex; gap: 0.7rem; }
  summary { cursor: pointer; color: var(--soft); font-size: 0.92rem; }
  pre, details code { display: block; white-space: pre-wrap; max-height: 20rem; overflow: auto; font-size: var(--tiny); color: var(--soft); margin: 0.4rem 0 0; }
</style>
