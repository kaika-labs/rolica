<script>
  import { flip } from 'svelte/animate'
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  import { tr } from './lang.svelte.js'
  import { TASK, plain, span } from './lib.js'
  import { move } from './motion.js'
  import { store } from './store.svelte.js'

  let { mission } = $props()
  let tasks = $derived(store.tasks(mission.id))
  const settled = (k) => ['done', 'cancelled'].includes(tasks.find((t) => t.key === k)?.status)
  const run = (t) => store.runs(t.id).at(-1)
  function line(t, r) {
    if (t.status === 'running') return r?.activity || tr`start`
    if (t.waiting) return t.waiting
    if (t.status === 'done') return plain(t.report?.summary_local || t.report?.summary) || tr`Done`
    const left = t.depends_on.filter((k) => !settled(k)).map((k) => tasks.find((x) => x.key === k)?.title)
    return mission.approved_version && left.length ? tr`Waits for: ${left.join(', ')}` : plain(t.about || t.brief)
  }
</script>

<div class="steps"><ol>
  {#each tasks as t (t.id)}
    {@const r = run(t)}
    <li animate:flip={move}>
      <button class="card {t.status}" class:sel={store.view.task === t.id} onclick={() => (store.view.task = store.view.task === t.id ? '' : t.id)}>
        <Avatar role={t.role} busy={t.status === 'running' && !mission.paused} cli={r?.harness ?? ''} size={42} />
        <span class="grow"><b class="cut">{t.title}</b><small class="cut">{line(t, r)}</small></span>
        <span class="st" style:color={TASK[t.status].color}>{#if t.status === 'done'}<Icon name="check" size={17} />{:else if t.status === 'blocked'}<Icon name="warn" size={17} />{/if}{TASK[t.status].text}
          <small class="num">{store.role(t.role)?.title ?? t.role}{r ? ` · ${span((r.ended ? new Date(r.ended) : store.now) - new Date(r.started))}` : ''}</small></span>
      </button>
    </li>
  {/each}
</ol></div>

<style>
  .steps { height: 100%; overflow-y: auto; padding: 1.2rem; }
  ol { list-style: none; margin: 0 auto; padding: 0; display: grid; grid-template-columns: minmax(0, 1fr); gap: 0.6rem; max-width: 52rem; }
  button { display: flex; align-items: center; gap: 1.1rem; width: 100%; padding: 0.85rem 1.1rem; transition: border-color 0.15s; }
  button:hover { border-color: var(--line2); }
  .sel { border-color: var(--run); }
  .running { border-color: color-mix(in srgb, var(--run) 50%, transparent); }
  .blocked { border-color: var(--bad); }
  .cancelled { opacity: 0.55; }
  b { display: block; font-weight: 600; }
  small { display: block; color: var(--dim); font-size: 0.88rem; font-weight: 400; }
  .st { text-align: right; font-weight: 600; font-size: 0.93rem; flex: none; }
  @container (max-width: 40rem) { .steps { padding: 0.8rem; } .st small { display: none; } button { gap: 0.8rem; padding: 0.75rem; } }
  .st :global(svg) { display: inline-block; vertical-align: -0.2rem; margin-right: 0.3rem; }
</style>
