<script>
  import { RUN, harness, span } from './lib.js'
  import { store } from './store.svelte.js'

  let { mission } = $props()
  let tasks = $derived(store.tasks(mission.id))
  let lanes = $derived(tasks.map((t) => ({ t, runs: store.runs(t.id) })).filter((l) => l.runs.length))
  let from = $derived(Math.min(...lanes.flatMap((l) => l.runs.map((r) => +new Date(r.started)))))
  let busy = $derived(lanes.some((l) => l.runs.some((r) => !r.ended)))
  let last = $derived(Math.max(from, ...lanes.flatMap((l) => l.runs.map((r) => (r.ended ? +new Date(r.ended) : store.now)))))
  // While work goes on, the scale starts at a minute so that the first bars do not jump about.
  let to = $derived(Math.max(from + (busy ? 60000 : 1000), last))
  const pct = (t) => (100 * (t - from)) / (to - from)
</script>

{#if lanes.length}
  <div class="time">
    <div class="bar"><span class="soft">Tiến trình</span><span class="dim num">{span(last - from)}{busy ? '' : ' tổng cộng'}</span></div>
    <div class="lanes">
      {#each lanes as { t, runs } (t.id)}
        <button class="lane" onclick={() => (store.view.task = t.id)}>
          <span class="cut name">{t.title}</span>
          <span class="track">
            {#each runs as r (r.id)}
              {@const a = +new Date(r.started)}
              {@const b = r.ended ? +new Date(r.ended) : store.now}
              <i class={r.status} style:left="{pct(a)}%" style:width="max(3px, {pct(b) - pct(a)}%)" style:--c={harness(r.harness).color} title="{harness(r.harness).name} · {RUN[r.status].text} · {span(b - a)}"></i>
            {/each}
          </span>
        </button>
      {/each}
    </div>
  </div>
{/if}

<style>
  .time { border-top: 1px solid var(--line); background: var(--panel); padding: 9px 16px 11px; flex: none; }
  .bar { display: flex; justify-content: space-between; font-size: 12px; margin-bottom: 4px; }
  .lanes { max-height: 132px; overflow-y: auto; }
  .lane { display: grid; grid-template-columns: 170px 1fr; gap: 14px; align-items: center; width: 100%; height: 22px; font-size: 12px; color: var(--soft); }
  .lane:hover { color: var(--text); }
  .track { position: relative; height: 10px; border-radius: 5px; background: var(--bg); overflow: hidden; }
  i { position: absolute; top: 0; bottom: 0; border-radius: 4px; background: var(--c); opacity: 0.78; }
  i.running { animation: beat 1.6s ease-in-out infinite; }
  i.failed, i.interrupted, i.cancelled, i.handed_off { opacity: 0.32; }
  @keyframes beat { 50% { opacity: 1; } }
</style>
