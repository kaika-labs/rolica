<script>
  import Icon from './Icon.svelte'
  import Menu from './Menu.svelte'
  import Place from './Place.svelte'
  import Row from './Row.svelte'
  import { placed, STATES } from './chats.js'
  import { tr } from './lang.svelte.js'
  import { look } from './look.svelte.js'
  import { flip } from 'svelte/animate'
  import { fold as fade, move } from './motion.js'
  import { act, store } from './store.svelte.js'

  /** The conversations beside the page, in the order the user likes. */
  let { onadd } = $props()
  const FEW = 5
  let all = $derived(store.chats())
  let pinned = $derived(all.filter((c) => c.pinned))
  /** How many of a group are shown, once somebody asked for more. */
  let more = $state({})
  let about = $state('')

  const DAY = 86400000
  const since = (t) => {
    const today = new Date(store.now).setHours(0, 0, 0, 0)
    const at = +new Date(t)
    return at >= today ? 0 : at >= today - DAY ? 1 : at >= today - 6 * DAY ? 2 : at >= today - 29 * DAY ? 3 : 4
  }
  let groups = $derived.by(() => {
    const rest = all.filter((c) => !c.pinned)
    if (look.group === 'project') return store.projects.map((p) => ({ id: p.id, name: placed(p), project: p, list: rest.filter((c) => c.project === p.id) }))
    if (look.group === 'state') return Object.entries(STATES).map(([k, s]) => ({ id: k, name: s.text, list: rest.filter((c) => store.chatState(c) === k) })).filter((g) => g.list.length)
    if (look.group === 'date') return [tr`Today`, tr`Yesterday`, tr`This week`, tr`This month`, tr`Older`].map((name, i) => ({ id: `d${i}`, name, list: rest.filter((c) => since(look.sort === 'created' ? c.created : c.active) === i) })).filter((g) => g.list.length)
    return [{ id: 'all', name: tr`Conversations`, list: rest }]
  })
  const folded = (id) => look.folded.includes(id)
  const fold = (id) => look.set('folded', folded(id) ? look.folded.filter((x) => x !== id) : [...look.folded, id])
  const one = (k, v, text) => ({ text, checked: look[k] === v, on: () => look.set(k, v) })
  const order = () => [
    { head: tr`Put together by` }, one('group', 'project', tr`Project`), one('group', 'date', tr`Date`), one('group', 'state', tr`How it stands`), one('group', 'none', tr`Not at all`),
    { head: tr`In the order of` }, one('sort', 'active', tr`Latest news`), one('sort', 'created', tr`When they began`), one('sort', 'name', tr`Title`),
  ]
  const edit = (p, v) => act('project.edit', { project: p.id, ...v })
  const place = (p) => [
    { icon: 'plus', text: tr`New conversation here`, on: () => store.begin(p.id) },
    { icon: 'folder', text: tr`Open folder`, on: () => act('project.open', { project: p.id }) },
    { icon: 'system', text: p.kind === 'desk' ? tr`Notes` : tr`Project settings`, on: () => (about = p.id) },
    p.kind !== 'desk' && { icon: 'pin', text: p.pinned ? tr`Unpin` : tr`Keep at the top`, on: () => edit(p, { pinned: !p.pinned }) },
    p.kind !== 'desk' && { icon: 'eye', text: tr`Hide this project`, ask: tr`Press again to hide it from the list`, on: () => edit(p, { archived: true }) },
  ]
</script>

<div class="list">
  {#if pinned.length}
    <h2><span class="grow">{tr`Kept at the top`}</span></h2>
    {#each pinned as c (c.id)}<div animate:flip={move} transition:fade><Row chat={c} /></div>{/each}
  {/if}
  <h2><span class="grow">{look.group === 'project' ? tr`Projects` : tr`Conversations`}</span><Menu label={tr`Order of the list`} icon="sort" size={16} items={order} />
    <button class="btn small quiet square" aria-label={tr`Add a project`} title={tr`Add a project`} onclick={onadd}><Icon name="addfolder" size={17} /></button></h2>
  {#each groups as g (g.id)}
    {@const shut = folded(g.id)}
    {@const n = more[g.id] ?? (look.group === 'project' ? FEW : 30)}
    {@const waits = shut ? g.list.filter((c) => store.chatState(c) === 'yours').length : 0}
    {#if look.group !== 'none'}
      <div class="group">
        <button class="fold" aria-expanded={!shut} onclick={() => fold(g.id)} title={g.project ? (g.project.kind === 'desk' ? tr`Work without a project` : g.project.path) : g.name}>
          <span class="way" class:shut><Icon name="chevron" size={14} /></span><span class="cut grow">{g.name}</span>{#if waits}<b class="num">{waits}</b>{/if}
        </button>
        {#if g.project}
          <span class="tools"><Menu label={tr`More for “${g.name}”`} items={() => place(g.project)} /></span>
          <button class="btn small quiet square" aria-label={tr`New conversation in ${g.name}`} title={tr`New conversation in ${g.name}`} onclick={() => store.begin(g.project.id)}><Icon name="plus" size={17} /></button>
        {/if}
      </div>
    {/if}
    {#if !shut}
      <div transition:fade>{#each g.list.slice(0, n) as c (c.id)}<div animate:flip={move} transition:fade><Row chat={c} deep={look.group !== 'none'} note={look.group === 'project' ? '' : placed(store.project[c.project])} /></div>{/each}
      {#if g.list.length > n}<button class="rest" onclick={() => (more = { ...more, [g.id]: n + 20 })}>{tr`Show ${Math.min(20, g.list.length - n)} more`}</button>
      {:else if n > 30 || (look.group === 'project' && n > FEW)}<button class="rest" onclick={() => (more = { ...more, [g.id]: undefined })}>{tr`Show fewer`}</button>{/if}
      {#if g.project && !g.list.length && !pinned.some((c) => c.project === g.id)}<p>{tr`Nothing here yet`}</p>{/if}</div>
    {/if}
  {/each}
</div>
{#if store.project[about]}<Place project={store.project[about]} onclose={() => (about = '')} />{/if}

<style>
  .list { flex: 1; overflow-y: auto; min-height: 9rem; margin: 0.3rem 0; }
  h2 { display: flex; align-items: center; font-size: var(--tiny); font-weight: 600; color: var(--dim); padding: 0.6rem 0 0.15rem 0.7rem; }
  .group { display: flex; align-items: center; border-radius: 0.65rem; }
  .group:hover { background: color-mix(in srgb, var(--lift) 65%, transparent); }
  .fold { flex: 1; min-width: 0; display: flex; align-items: center; gap: 0.5rem; min-height: 2.15rem; padding: 0 0.3rem 0 0.45rem; font-weight: 600; border-radius: inherit; }
  .way { transform: rotate(90deg); transition: transform 0.15s; color: var(--dim); }
  .way.shut { transform: none; }
  .fold b { min-width: 1.3rem; border-radius: 0.7rem; padding: 0 0.35rem; background: var(--you); color: var(--you-ink); font-size: var(--tiny); text-align: center; }
  .tools { width: 0; overflow: hidden; }
  .group:hover .tools, .group:focus-within .tools, .tools:has(:global(.shown)) { width: auto; overflow: visible; }
  @media (hover: none) { .tools { width: auto; overflow: visible; } }
  .rest, p { padding: 0.25rem 0.7rem 0.4rem 2.4rem; font-size: var(--tiny); color: var(--dim); text-align: left; }
  .rest { min-height: 1.9rem; }
  .rest:hover { color: var(--text); }
</style>
