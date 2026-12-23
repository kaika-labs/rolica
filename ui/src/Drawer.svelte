<script>
  import { tick } from 'svelte'
  import Diff from './Diff.svelte'
  import Icon from './Icon.svelte'
  import Md from './Md.svelte'
  import { ACCESS, RUN, TASK, clock, count, harness, parseDiff, span } from './lib.js'
  import { get, store } from './store.svelte.js'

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
    get(`/api/tasks/${id}/diff`).then((r) => id === store.view.task && (files = parseDiff(r.diff)), (e) => store.toast(e.message))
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
  const TABS = [['log', 'Nhật ký'], ['report', 'Báo cáo'], ['diff', 'Thay đổi'], ['brief', 'Đề bài']]
  const SEV = { high: ['Nặng', 'var(--bad)'], medium: ['Vừa', 'var(--you)'], low: ['Nhẹ', 'var(--dim)'] }
  const pretty = (s) => {
    try {
      return JSON.stringify(JSON.parse(s), null, 2).replaceAll('\\n', '\n')
    } catch {
      return s
    }
  }
</script>

{#if task}
  <aside aria-label="Chi tiết công việc">
    <header>
      <span class="ic"><Icon name={task.role} size={18} /></span>
      <div class="cut">
        <b class="cut">{task.title}</b>
        <small class="cut"><span style:color={TASK[task.status].color}>{TASK[task.status].text}</span> · {store.role(task.role)?.title ?? task.role} · {ACCESS[task.access]}</small>
      </div>
      <button class="btn quiet" onclick={() => (store.view.task = '')} aria-label="Đóng"><Icon name="close" /></button>
    </header>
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

    <div class="pane" bind:this={pane} onscroll={() => (stick = pane.scrollHeight - pane.scrollTop - pane.clientHeight < 60)}>
      {#if tab === 'log'}
        {#if !run}<p class="dim">Chưa có agent nào nhận việc này. {task.waiting}</p>{/if}
        {#if store.log.more}<button class="btn quiet" onclick={() => store.olderLog()}>Phần trước đó</button>{/if}
        {#each entries as e (e.seq)}
          {#if e.kind === 'text'}<div class="say"><Md text={e.text} /></div>
          {:else if e.kind === 'thinking'}<details class="th"><summary>Suy nghĩ</summary><p>{e.text}</p></details>
          {:else if e.kind === 'prompt'}<details class="th"><summary>Đề bài gửi cho agent</summary><pre>{e.text}</pre></details>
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
          {#if r.verdict}<p class="verdict" style:color={r.verdict === 'pass' ? 'var(--ok)' : 'var(--bad)'}>{r.verdict === 'pass' ? 'Đạt' : 'Yêu cầu sửa'}</p>{/if}
          <Md text={r.summary} />
          {#if r.findings.length}
            <h3>Phát hiện</h3>
            {#each r.findings as f}
              <div class="find">
                <span style:color={SEV[f.severity]?.[1]}>{SEV[f.severity]?.[0] ?? f.severity}</span>
                <div><b>{f.title}</b>{#if f.file}<code>{f.file}{f.line ? `:${f.line}` : ''}</code>{/if}<Md text={f.detail} /></div>
              </div>
            {/each}
          {/if}
          {#if r.evidence.length}<h3>Bằng chứng</h3><ul>{#each r.evidence as e}<li>{e}</li>{/each}</ul>{/if}
          {#if r.learnings.length}<h3>Điều học được</h3><ul>{#each r.learnings as l}<li>{l.note}</li>{/each}</ul>{/if}
        {:else}<p class="dim">Chưa có báo cáo.</p>{/if}
      {:else if tab === 'diff'}
        {#if files === null}<p class="dim">Đang tải…</p>{:else if !files.length}<p class="dim">Chưa có thay đổi.</p>{/if}
        {#each files ?? [] as f (f.path)}
          <section class="file"><h4><code class="cut">{f.path}</code><span class="num"><b class="a">+{f.add}</b> <b class="d">−{f.del}</b></span></h4><Diff file={f} /></section>
        {/each}
      {:else}
        <Md text={task.brief} />
        {#if task.acceptance.length}<h3>Tiêu chí</h3><ul>{#each task.acceptance as a}<li>{a}</li>{/each}</ul>{/if}
        {#if task.feedback.length}<h3>Góp ý cần xử lý</h3>{#each task.feedback as f}<Md text={f} />{/each}{/if}
        {#if task.files.length}<h3>Phạm vi</h3><p><code>{task.files.join(', ')}</code></p>{/if}
      {/if}
    </div>
    {#if run && tab === 'log'}
      <footer class="num">
        <span>{RUN[run.status].text}</span>
        <span>{span((run.ended ? new Date(run.ended) : store.now) - new Date(run.started))}</span>
        <span>{run.usage.tool_calls} thao tác</span>
        <span>{count(run.usage.input_tokens)} vào, {count(run.usage.output_tokens)} ra, {count(run.usage.cached_tokens)} cache</span>
        {#if run.model}<span>{run.model}</span>{/if}
      </footer>
    {/if}
  </aside>
{/if}

<style>
  aside { position: absolute; right: 0; top: 0; bottom: 0; width: min(620px, 100%); background: var(--panel); border-left: 1px solid var(--line2); box-shadow: -24px 0 50px rgb(0 0 0 / 0.38); display: flex; flex-direction: column; animation: slide 0.32s var(--ease); z-index: 5; }
  @keyframes slide { from { transform: translateX(40px); opacity: 0; } }
  header { display: flex; align-items: center; gap: 12px; padding: 12px 8px 8px 18px; }
  header div { flex: 1; }
  header b { display: block; font-weight: 650; font-size: 15px; }
  header small { display: block; color: var(--dim); }
  .ic { color: var(--soft); }
  .runs { display: flex; flex-wrap: wrap; gap: 5px; padding: 2px 18px 8px; }
  .runs button { display: flex; align-items: center; gap: 6px; font-size: 12px; padding: 2px 9px; border-radius: 6px; border: 1px solid var(--line); color: var(--soft); }
  .runs button.on { border-color: var(--line2); background: var(--lift); color: var(--text); }
  .runs i { width: 6px; height: 6px; border-radius: 50%; }
  .tabs { display: flex; gap: 18px; padding: 0 18px; border-bottom: 1px solid var(--line); }
  .tabs button { padding: 7px 0 8px; color: var(--dim); font-weight: 550; box-shadow: 0 1px 0 0 transparent; }
  .tabs button:hover { color: var(--soft); }
  .tabs button.on { color: var(--text); box-shadow: inset 0 -2px 0 var(--you); }
  .pane { flex: 1; overflow: auto; padding: 14px 18px; overscroll-behavior: contain; overflow-wrap: anywhere; }
  .say { margin: 9px 0; }
  .live { opacity: 0.75; }
  .tool > button { display: flex; align-items: center; gap: 9px; width: 100%; padding: 2px 6px; margin: 0 -6px; border-radius: 6px; color: var(--soft); font-size: 12.5px; }
  .tool > button:hover { background: var(--raise); }
  .tool i { width: 6px; height: 6px; border-radius: 50%; background: var(--ok); flex: none; }
  .tool i.bad { background: var(--bad); }
  .tool i.wait { background: var(--run); animation: blink 1s infinite; }
  @keyframes blink { 50% { opacity: 0.25; } }
  .tool code { flex: 1; }
  time { color: var(--dim); font-size: 11px; }
  .tool pre, .th pre { white-space: pre-wrap; margin: 4px 0 8px 15px; padding: 9px 11px; background: var(--bg); border-radius: 8px; max-height: 340px; overflow: auto; font-size: 11.5px; color: var(--soft); }
  .th { color: var(--dim); font-size: 12.5px; margin: 4px 0; }
  .th summary { cursor: pointer; }
  .th p { white-space: pre-wrap; margin: 4px 0 8px 15px; }
  .notice { color: var(--you); white-space: pre-wrap; margin: 6px 0; }
  .error { color: var(--bad); white-space: pre-wrap; margin: 6px 0; }
  .now { display: flex; gap: 9px; align-items: center; color: var(--run); font-size: 12.5px; margin-top: 10px; }
  .now span { width: 7px; height: 7px; border-radius: 50%; background: var(--run); animation: blink 1.1s infinite; }
  .verdict { font-weight: 650; margin-bottom: 7px; }
  h3 { font-weight: 650; margin: 18px 0 6px; }
  ul { margin: 0; padding-left: 19px; }
  li { margin: 3px 0; }
  .find { display: grid; grid-template-columns: 42px 1fr; gap: 8px; padding: 7px 0; border-top: 1px solid var(--line); }
  .find b { font-weight: 600; }
  .find code { margin-left: 8px; color: var(--dim); }
  .file { border: 1px solid var(--line); border-radius: 9px; overflow: hidden; margin-bottom: 11px; }
  h4 { margin: 0; display: flex; justify-content: space-between; gap: 12px; padding: 7px 12px; background: var(--raise); font-weight: 500; }
  .a { color: var(--ok); font-weight: 500; }
  .d { color: var(--bad); font-weight: 500; }
  footer { display: flex; flex-wrap: wrap; gap: 3px 15px; padding: 8px 18px; border-top: 1px solid var(--line); color: var(--dim); font-size: 11.5px; }
</style>
