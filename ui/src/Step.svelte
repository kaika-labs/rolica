<script>
  import { tick } from 'svelte'
  import Avatar from './Avatar.svelte'
  import Diff from './Diff.svelte'
  import Grip from './Grip.svelte'
  import Icon from './Icon.svelte'
  import { look } from './look.svelte.js'
  import { slip } from './motion.js'
  import Md from './Md.svelte'
  import Model from './Model.svelte'
  import Said from './Said.svelte'
  import { tr } from './lang.svelte.js'
  import { ACCESS, LEVEL, LEVELS, RUN, TASK, clock, count, effortName, harness, parseDiff, span, title, withWhat } from './lib.js'
  import { act, get, store } from './store.svelte.js'

  let task = $derived(store.task[store.view.task])
  let runs = $derived(task ? store.runs(task.id) : [])
  let picked = $state('')
  let run = $derived(runs.find((r) => r.id === picked) ?? runs.at(-1))
  let tab = $state('log')
  let files = $state.raw(null)
  let pane = $state()
  let stick = true
  let open = $state({})

  $effect(() => {
    store.view.task
    picked = ''
    files = null
    open = {}
    tab = task?.status === 'done' && task.report ? 'report' : runs.length ? 'log' : 'brief'
  })
  $effect(() => {
    if (tab === 'log') store.openLog(run?.id ?? '')
    else store.openLog('')
  })
  $effect(() => {
    if (tab !== 'diff' || !task) return
    task.status
    const id = task.id
    get('task.diff', { id }).then((r) => id === store.view.task && (files = parseDiff(r.diff)), (e) => store.toast(e.message))
  })
  $effect(() => {
    store.log
    store.live
    if (stick && tab === 'log') tick().then(() => pane && (pane.scrollTop = pane.scrollHeight))
  })

  /** A tool call and its result are one line. */
  let entries = $derived.by(() => {
    const out = []
    const calls = new Map()
    for (const e of store.log.entries) {
      if (e.kind === 'tool_end') {
        const c = calls.get(e.data.id)
        if (c) Object.assign(c, { ok: e.data.ok, output: e.text })
        continue
      }
      const x = { ...e }
      if (e.kind === 'tool') calls.set(e.data.id, x)
      out.push(x)
    }
    return out
  })
  const TABS = [['log', tr`What it is doing`], ['report', tr`Report`], ['diff', tr`Changes`], ['brief', tr`Request`]]
  let mission = $derived(task && store.mission[task.mission])
  /** Who does it can be changed until somebody has begun. */
  let movable = $derived(task && ['pending', 'blocked'].includes(task.status) && mission && !['merged', 'rejected', 'cancelled'].includes(mission.status))
  let fits = $derived(task ? store.roles.filter((r) => r.access === task.access && r.gate === task.gate && !['leader', 'context-keeper'].includes(r.name)) : [])
  let clis = $derived(task ? Object.values(store.harness).filter((h) => h.installed && !(h.max_access === 'read' && task.access !== 'read') && !(h.max_access === 'verify' && task.access === 'write')) : [])
  /** What it comes to as things stand; the leader or the user may have chosen, or the difficulty did. */
  let who = $derived(task && store.who[task.id])
  $effect(() => {
    if (movable) store.askWho(mission.id)
  })
  let cli = $derived(task?.cli || who?.cli || '')
  /** Counts what was refused, so that the fields go back to what is true. */
  let refused = $state(0)
  let help = $state('')
  async function assign(x) {
    if (!(await act('mission.assign', { id: mission.id, task: task.key, ...x }))) refused++
  }
  async function retry() {
    if (await act('task.retry', { id: task.id, text: help })) help = ''
  }
  const SEV = { high: [tr`Serious`, 'var(--bad)'], medium: [tr`Medium`, 'var(--you)'], low: [tr`Minor`, 'var(--dim)'] }
  const pretty = (s) => {
    try {
      return JSON.stringify(JSON.parse(s), null, 2).replaceAll('\\n', '\n')
    } catch {
      return s
    }
  }
</script>

{#if task}
  <aside aria-label={tr`Details of the task`} style:--step={look.wide('step', '40rem')} in:slip out:slip={{ duration: 160 }}>
    <Grip name="step" edge="left" min={24} max={90} label={tr`Width of the details`} />
    <header>
      <Avatar role={task.role} size={44} busy={task.status === 'running'} cli={run?.harness ?? task.cli} />
      <div class="grow"><b>{task.title}</b><small><span style:color={TASK[task.status].color}>{TASK[task.status].text}</span> · {store.role(task.role)?.title ?? task.role} · <span title={ACCESS[task.access][1]}>{ACCESS[task.access][0].toLowerCase()}</span></small></div>
      {#if run?.status === 'running'}<button class="btn small" onclick={() => act('run.stop', { id: run.id })} title={tr`Stop this person; the work is handed out again`}><Icon name="stop" size={15} />{tr`Stop`}</button>{/if}
      <button class="btn quiet square" onclick={() => (store.view.task = '')} aria-label={tr`Close`}><Icon name="close" size={19} /></button>
    </header>
    {#if task.status === 'blocked'}
      <form class="stuck" onsubmit={(e) => { e.preventDefault(); retry() }}>
        <p><b>{tr`This task is stuck.`}</b> {tr`${task.waiting} The leader is looking for a way; you can also add some guidance and have it done again.`}</p>
        <div class="row"><input class="field" bind:value={help} placeholder={tr`More guidance (optional)`} /><button class="btn main">{tr`Do it again`}</button></div>
      </form>
    {/if}
    {#if movable}
      {#key refused}<div class="who">
        <label>{tr`Who does it`}<select class="field" value={task.role} onchange={(e) => assign({ role: e.target.value })}>{#each fits as r (r.name)}<option value={r.name}>{r.title}</option>{/each}{#if !fits.some((r) => r.name === task.role)}<option value={task.role}>{task.role}</option>{/if}</select></label>
        <label>{tr`How difficult it is`}<select class="field" value={who?.difficulty ?? task.difficulty ?? 'normal'} onchange={(e) => assign({ difficulty: e.target.value })}>{#each LEVELS as l (l)}<option value={l}>{LEVEL[l]}</option>{/each}</select></label>
        <label>{tr`Uses the AI`}<select class="field" value={task.cli} onchange={(e) => assign({ cli: e.target.value })}><option value="">{who?.cli ? tr`${harness(who.cli).name} (automatic)` : tr`Automatic`}</option>{#each clis as h (h.name)}<option value={h.name}>{harness(h.name).name}</option>{/each}</select></label>
        {#if store.harness[cli]}
          {@const own = task.model || task.effort || task.ultracode}
          <div class="all"><Model h={store.harness[cli]} model={task.model} effort={task.effort ?? ''} ultracode={!!task.ultracode} swarm empty={own || !who ? tr`By difficulty` : tr`${who.title || tr`the maker's own choice`} (by difficulty)`} usual={task.model ? '' : !task.effort && who?.effort ? tr`${effortName(who.effort)} (by difficulty)` : tr`By difficulty`} onpick={(x) => assign({ cli, ...x })} /></div>
          {#if who?.missing}<p class="all lost">{tr`${who.missing} is not offered any more, so ${who.title || tr`the maker's own choice`} works in its place.`}</p>{/if}
          {#if who?.wanted}<p class="all lost">{who.effort ? tr`This model cannot think at the level “${effortName(who.wanted)}”, so it works at “${effortName(who.effort)}”.` : tr`This model cannot be told how hard to think.`}</p>{/if}
        {/if}
      </div>{/key}
    {/if}
    {#if runs.length}
      <div class="runs">
        {#each runs as r, i (r.id)}
          <button class:on={r.id === run?.id} onclick={() => ((picked = r.id), (tab = 'log'))} title={RUN[r.status].text}>
            <i style:background={RUN[r.status].color}></i>{harness(r.harness).name}{runs.length > 1 ? ` #${i + 1}` : ''}
          </button>
        {/each}
      </div>
    {/if}
    <div class="tabs" role="tablist">
      {#each TABS.filter(([k]) => k !== 'diff' || task.access === 'write') as [k, name]}
        <button role="tab" aria-selected={tab === k} class:on={tab === k} onclick={() => (tab = k)}>{name}</button>
      {/each}
    </div>

    <div class="pane" bind:this={pane} onscroll={() => pane && (stick = pane.scrollHeight - pane.scrollTop - pane.clientHeight < 60)}>
      {#if tab === 'log'}
        {#if !run}<p class="dim">{tr`Nobody has started this yet. ${task.status === 'blocked' ? '' : task.waiting}`}</p>{/if}
        {#if store.log.more}<button class="btn small quiet" onclick={() => store.olderLog()}>{tr`Earlier part`}</button>{/if}
        {#each entries as e (e.seq)}
          {#if e.kind === 'text'}<div class="say"><Said text={e.text} /></div>
          {:else if e.kind === 'thinking'}<details class="th"><summary>{tr`Thinking`}</summary><Said text={e.text}>{#snippet show([t])}<p>{t}</p>{/snippet}</Said></details>
          {:else if e.kind === 'prompt'}<details class="th"><summary>{tr`Request that was sent`}</summary><Said text={e.text}>{#snippet show([t])}<pre>{t}</pre>{/snippet}</Said></details>
          {:else if e.kind === 'tool'}
            <div class="tool">
              <button onclick={() => (open[e.seq] = !open[e.seq])}>
                <i class:bad={e.ok === false} class:wait={e.ok === undefined && run?.status === 'running'}></i><code class="cut">{e.text}</code><time>{clock(e.at)}</time>
              </button>
              {#if open[e.seq]}
                {#if e.data.input}<pre>{pretty(e.data.input)}</pre>{/if}
                {#if e.output}<pre>{e.output}</pre>{/if}
              {/if}
            </div>
          {:else}<p class={e.kind}>{e.text}</p>{/if}
        {/each}
        {#if run?.status === 'running'}
          {#if store.live[run.id]}<div class="say live"><Md text={store.live[run.id]} /></div>{/if}
          <p class="now"><span></span>{run.activity}</p>
        {/if}
      {:else if tab === 'report'}
        {#if task.report}
          {@const r = task.report}
          {#if r.verdict}<p class="verdict" style:color={r.verdict === 'pass' ? 'var(--ok)' : 'var(--bad)'}>{r.verdict === 'pass' ? tr`Passed` : tr`Changes requested`}</p>{/if}
          <Said text={r.summary} />
          {#if r.findings.length}
            <h3>{tr`What should change`}</h3>
            {#each r.findings as f}
              <div class="find">
                <span style:color={SEV[f.severity]?.[1]}>{SEV[f.severity]?.[0] ?? f.severity}</span>
                <Said text={[f.title, f.detail]}>{#snippet show([title, detail])}<b>{title}</b>{#if f.file}<code>{f.file}{f.line ? `:${f.line}` : ''}</code>{/if}<Md text={detail} />{/snippet}</Said>
              </div>
            {/each}
          {/if}
          {#if r.evidence.length}<h3>{tr`Evidence`}</h3><Said text={r.evidence}>{#snippet show(all)}<ul>{#each all as e}<li>{e}</li>{/each}</ul>{/snippet}</Said>{/if}
          {#if r.learnings.length}<h3>{tr`What was learned`}</h3><Said text={r.learnings.map((l) => l.note)}>{#snippet show(all)}<ul>{#each all as l}<li>{l}</li>{/each}</ul>{/snippet}</Said>{/if}
        {:else}<p class="dim">{tr`No report yet.`}</p>{/if}
      {:else if tab === 'diff'}
        {#if files === null}<p class="dim">{tr`Loading…`}</p>{:else if !files.length}<p class="dim">{tr`No changes yet.`}</p>{/if}
        {#each files ?? [] as f (f.path)}
          <section class="file"><h4><code class="cut">{f.path}</code><span class="num"><b class="a">+{f.add}</b> <b class="d">−{f.del}</b></span></h4><Diff file={f} /></section>
        {/each}
      {:else}
        {#if task.about}<p>{task.about}</p>{/if}
        <Said text={task.brief} />
        {#if task.acceptance.length}<h3>{tr`Criteria`}</h3><Said text={task.acceptance}>{#snippet show(all)}<ul>{#each all as a}<li>{a}</li>{/each}</ul>{/snippet}</Said>{/if}
        {#if task.feedback.length}<h3>{tr`Comments to deal with`}</h3>{#each task.feedback as f}<Said text={f} />{/each}{/if}
        {#if task.files.length}<h3>{tr`Scope`}</h3><p><code>{task.files.join(', ')}</code></p>{/if}
      {/if}
    </div>
    {#if run && tab === 'log'}
      <footer class="num">
        <span>{RUN[run.status].text}</span>
        <span>{span((run.ended ? new Date(run.ended) : store.now) - new Date(run.started))}</span>
        <span>{tr`${run.usage.tool_calls} {0:step|steps}`}</span>
        {#if run.usage.input_tokens + run.usage.output_tokens}<span title={tr`A token is the unit in which AI makers count text: ${count(run.usage.input_tokens)} read, ${count(run.usage.output_tokens)} written, ${count(run.usage.cached_tokens)} used again`}>{count(run.usage.input_tokens + run.usage.output_tokens)} token</span>{/if}
        <span>{[harness(run.harness).name, withWhat(title(store.harness[run.harness], run.used_model || run.model), run.used_effort || run.effort, run.ultracode)].filter(Boolean).join(', ')}</span>
      </footer>
    {/if}
  </aside>
{/if}

<style>
  aside { position: absolute; right: 0; top: 0; bottom: 0; width: min(var(--step), 100% - 1.2rem); background: var(--panel); border-left: 1px solid var(--line2); box-shadow: -1rem 0 2.5rem var(--shade); display: flex; flex-direction: column; z-index: 5; }
  header { display: flex; align-items: center; gap: 0.9rem; padding: 0.8rem 0.6rem 0.6rem 1.2rem; }
  b { font-weight: 600; }
  header b { display: block; font-size: 1.08rem; line-height: 1.35; }
  header small { display: block; color: var(--dim); font-size: 0.89rem; }
  .stuck { margin: 0 1.2rem 0.8rem; padding: 0.9rem 1rem; border-radius: 0.8rem; background: var(--bad-soft); display: grid; gap: 0.7rem; overflow-wrap: anywhere; font-size: 0.95rem; }
  .who { display: flex; flex-wrap: wrap; gap: 0.7rem; padding: 0 1.2rem 0.8rem; }
  .who label { flex: 1; min-width: 9rem; display: grid; gap: 0.2rem; font-size: var(--tiny); color: var(--dim); }
  .who .all { flex: 1 1 100%; min-width: 0; }
  .who .lost { color: var(--you-text); font-size: var(--tiny); }
  .who select { text-overflow: ellipsis; color: var(--text); font-size: 0.95rem; }
  .runs { display: flex; flex-wrap: wrap; gap: 0.35rem; padding: 0 1.2rem 0.6rem; }
  .runs button { display: flex; align-items: center; gap: 0.45rem; font-size: var(--tiny); padding: 0.15rem 0.7rem; border-radius: 0.5rem; border: 1px solid var(--line); color: var(--soft); }
  .runs button.on { border-color: var(--line2); background: var(--raise); color: var(--text); }
  .runs i { width: 0.45rem; height: 0.45rem; border-radius: 50%; }
  .tabs { display: flex; gap: 1.4rem; padding: 0 1.2rem; border-bottom: 1px solid var(--line); }
  .tabs button { padding: 0.5rem 0; color: var(--dim); font-weight: 500; }
  .tabs button:hover { color: var(--soft); }
  .tabs button.on { color: var(--text); font-weight: 600; box-shadow: inset 0 -2px 0 var(--text); }
  .pane { flex: 1; overflow: auto; padding: 1rem 1.2rem; overscroll-behavior: contain; overflow-wrap: anywhere; }
  .say { margin: 0.7rem 0; }
  .live { opacity: 0.75; }
  .tool > button { display: flex; align-items: center; gap: 0.65rem; width: 100%; padding: 0.2rem 0.45rem; margin: 0 -0.45rem; border-radius: 0.4rem; color: var(--soft); font-size: 0.9rem; }
  .tool > button:hover { background: var(--raise); }
  .tool i { width: 0.45rem; height: 0.45rem; border-radius: 50%; background: var(--ok); flex: none; }
  .tool i.bad { background: var(--bad); }
  .tool i.wait { background: var(--run); animation: blink 1s infinite; }
  @keyframes blink { 50% { opacity: 0.25; } }
  .tool code { flex: 1; }
  time { color: var(--dim); font-size: var(--tiny); }
  .tool pre, .th pre { white-space: pre-wrap; margin: 0.25rem 0 0.6rem 1.1rem; padding: 0.65rem 0.8rem; background: var(--bg); border-radius: 0.6rem; max-height: 22rem; overflow: auto; font-size: var(--tiny); color: var(--soft); }
  .th { color: var(--dim); font-size: 0.9rem; margin: 0.3rem 0; }
  .th summary { padding: 0.35rem 0; cursor: pointer; }
  .th p { white-space: pre-wrap; margin: 0.25rem 0 0.6rem 1.1rem; }
  .notice { color: var(--you-text); white-space: pre-wrap; margin: 0.4rem 0; }
  .error { color: var(--bad); white-space: pre-wrap; margin: 0.4rem 0; }
  .now { display: flex; gap: 0.65rem; align-items: center; color: var(--run); font-size: 0.92rem; font-weight: 500; margin-top: 0.7rem; }
  .now span { width: 0.55rem; height: 0.55rem; border-radius: 50%; background: var(--run); animation: blink 1.1s infinite; }
  .verdict { font-weight: 700; margin-bottom: 0.5rem; }
  h3 { font-weight: 600; margin: 1.3rem 0 0.4rem; }
  ul { margin: 0; padding-left: 1.3rem; }
  li { margin: 0.2rem 0; }
  .find { display: grid; grid-template-columns: 3rem 1fr; gap: 0.6rem; padding: 0.55rem 0; border-top: 1px solid var(--line); }
  .find > span { font-weight: 600; font-size: 0.9rem; }
  .find code { margin-left: 0.6rem; color: var(--dim); }
  .file { border: 1px solid var(--line); border-radius: 0.7rem; overflow: hidden; margin-bottom: 0.8rem; }
  h4 { display: flex; justify-content: space-between; gap: 0.9rem; padding: 0.5rem 0.9rem; background: var(--raise); }
  .a { color: var(--ok); }
  .d { color: var(--bad); }
  footer { display: flex; flex-wrap: wrap; gap: 0.2rem 1.1rem; padding: 0.6rem 1.2rem; border-top: 1px solid var(--line); color: var(--dim); font-size: var(--tiny); }
</style>
