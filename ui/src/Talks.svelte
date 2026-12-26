<script>
  import Icon from './Icon.svelte'
  import Row from './Row.svelte'
  import { placed } from './chats.js'
  import { tr } from './lang.svelte.js'
  import { ago } from './lib.js'
  import { act, get, store } from './store.svelte.js'

  /** All conversations, also those put away, and a search through all that was said. */
  let words = $state('')
  let away = $state(false)
  let input = $state()
  let found = $state.raw(null)
  let old = $state.raw([])
  let hidden = $derived(Object.values(store.project).filter((p) => p.archived))
  let shown = $state(60)

  $effect(() => {
    store.asked
    input?.focus()
  })
  // What was put away is not in the snapshot; what changes meanwhile arrives by itself.
  $effect(() => {
    get('chat.list', { archived: true }).then((r) => (old = r), (e) => store.toast(e.message))
  })
  $effect(() => {
    const text = words.trim()
    if (!text) return void (found = null)
    const t = setTimeout(() => get('chat.search', { text }).then((r) => words.trim() === text && (found = r), (e) => store.toast(e.message)), 200)
    return () => clearTimeout(t)
  })
  /** The store knows better when it knows it at all. */
  const now = (c) => (c.id in store.gone ? null : (store.chat[c.id] ?? c))
  const note = (c) => `${placed(store.project[c.project])} · ${ago(c.archived ?? c.active, store.now)}`
  let list = $derived.by(() => {
    if (found) return found.map((x) => ({ c: now(x.chat), said: x.said })).filter((x) => x.c)
    if (!away) return store.chats('', 'active').map((c) => ({ c }))
    const all = Object.fromEntries([...old, ...Object.values(store.chat)].map((c) => [c.id, now(c)]))
    return Object.values(all).filter((c) => c?.archived).sort((a, b) => (a.archived < b.archived ? 1 : -1)).map((c) => ({ c }))
  })
</script>

<div class="page"><div>
  <h1>{tr`All conversations`}</h1>
  <label class="find"><Icon name="search" size={19} /><input bind:this={input} bind:value={words} placeholder={tr`A title, a project or something that was said`} aria-label={tr`Search in all conversations`} autocomplete="off" /></label>
  {#if !found}
    <div class="tabs" role="tablist">
      <button role="tab" aria-selected={!away} class:on={!away} onclick={() => ((away = false), (shown = 60))}>{tr`At hand`}</button>
      <button role="tab" aria-selected={away} class:on={away} onclick={() => ((away = true), (shown = 60))}>{tr`Put away`}</button>
    </div>
  {/if}
  <div class="card all">
    {#each list.slice(0, shown) as { c, said } (c.id)}<Row chat={c} note={`${note(c)}${found && c.archived ? ` · ${tr`put away`}` : ''}${said ? ` · ${said}` : ''}`} />
    {:else}<p class="dim">{found ? tr`Nothing found. Try fewer or other words.` : away ? tr`Nothing was put away yet.` : tr`There are no conversations yet.`}</p>{/each}
    {#if list.length > shown}<button class="btn small quiet" onclick={() => (shown += 60)}>{tr`Show more`}</button>{/if}
  </div>
  {#if hidden.length && !found}
    <h2>{tr`Hidden projects`}</h2>
    <div class="card all">
      {#each hidden as p (p.id)}<div class="hid"><Icon name="folder" size={18} /><span class="grow"><b class="cut">{p.name}</b><small class="cut dim">{p.path}</small></span><button class="btn small" onclick={() => act('project.edit', { project: p.id, archived: false })}>{tr`Show again`}</button></div>{/each}
    </div>
  {/if}
</div></div>

<style>
  .find { display: flex; align-items: center; gap: 0.7rem; margin-top: 1.1rem; padding: 0 1rem; background: var(--panel); border: 1.5px solid var(--line2); border-radius: 1rem; color: var(--dim); }
  .find:focus-within { border-color: var(--run); box-shadow: 0 0 0 3px color-mix(in srgb, var(--run) 28%, transparent); }
  .find input { flex: 1; min-width: 0; border: 0; outline: none; background: none; color: var(--text); min-height: 3rem; font-size: 1.05rem; }
  .find input::placeholder { color: var(--dim); }
  .tabs { display: flex; gap: 0.3rem; margin-top: 1rem; }
  .tabs button { padding: 0.4rem 1rem; border-radius: 0.65rem; font-weight: 500; color: var(--soft); }
  .tabs .on { background: var(--lift); color: var(--text); font-weight: 600; }
  .all { margin-top: 0.8rem; padding: 0.4rem; display: grid; grid-template-columns: minmax(0, 1fr); gap: 0.1rem; }
  .all > p { padding: 1rem; }
  .hid { display: flex; align-items: center; gap: 0.8rem; padding: 0.4rem 0.6rem 0.4rem 0.85rem; color: var(--soft); }
  b { display: block; font-weight: 600; color: var(--text); }
  small { display: block; }
</style>
