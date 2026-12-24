<script>
  import { tick } from 'svelte'
  import Avatar from './Avatar.svelte'
  import Diff from './Diff.svelte'
  import Icon from './Icon.svelte'
  import Md from './Md.svelte'
  import { ACCESS, RUN, TASK, clock, count, harness, parseDiff, span } from './lib.js'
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
  const TABS = [['log', 'Đang làm gì'], ['report', 'Báo cáo'], ['diff', 'Thay đổi'], ['brief', 'Yêu cầu']]
  let mission = $derived(task && store.mission[task.mission])
  /** Who does it can be changed until somebody has begun. */
  let movable = $derived(task && ['pending', 'blocked'].includes(task.status) && mission && !['merged', 'rejected', 'cancelled'].includes(mission.status))
  let fits = $derived(task ? store.roles.filter((r) => r.access === task.access && r.gate === task.gate && !['leader', 'context-keeper'].includes(r.name)) : [])
  let clis = $derived(task ? Object.values(store.harness).filter((h) => h.installed && !(h.max_access === 'read' && task.access !== 'read') && !(h.max_access === 'verify' && task.access === 'write')) : [])
  let models = $derived(task?.cli ? (store.harness[task.cli]?.models ?? []) : [])
  let help = $state('')
  const assign = (x) => act('mission.assign', { id: mission.id, task: task.key, ...x })
  async function retry() {
    if (await act('task.retry', { id: task.id, text: help })) help = ''
  }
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
      <Avatar role={task.role} size={44} busy={task.status === 'running'} cli={run?.harness ?? task.cli} />
      <div class="grow"><b>{task.title}</b><small><span style:color={TASK[task.status].color}>{TASK[task.status].text}</span> · {store.role(task.role)?.title ?? task.role} · <span title={ACCESS[task.access][1]}>{ACCESS[task.access][0].toLowerCase()}</span></small></div>
      {#if run?.status === 'running'}<button class="btn small" onclick={() => act('run.stop', { id: run.id })} title="Dừng người này; việc sẽ được giao lại"><Icon name="stop" size={15} />Dừng</button>{/if}
      <button class="btn quiet square" onclick={() => (store.view.task = '')} aria-label="Đóng"><Icon name="close" size={19} /></button>
    </header>
    {#if task.status === 'blocked'}
      <form class="stuck" onsubmit={(e) => { e.preventDefault(); retry() }}>
        <p><b>Việc này bị vướng.</b> {task.waiting} Trưởng nhóm đang tìm cách xử lý; bạn cũng có thể chỉ thêm rồi cho làm lại.</p>
        <div class="row"><input class="field" bind:value={help} placeholder="Chỉ dẫn thêm (không bắt buộc)" /><button class="btn main">Làm lại</button></div>
      </form>
    {/if}
    {#if movable}
      <div class="who">
        <label>Người làm<select class="field" value={task.role} onchange={(e) => assign({ role: e.target.value })}>{#each fits as r (r.name)}<option value={r.name}>{r.title}</option>{/each}{#if !fits.some((r) => r.name === task.role)}<option value={task.role}>{task.role}</option>{/if}</select></label>
        <label>Dùng AI<select class="field" value={task.cli} onchange={(e) => assign({ cli: e.target.value, model: '' })}><option value="">Tự chọn</option>{#each clis as h (h.name)}<option value={h.name}>{harness(h.name).name}</option>{/each}</select></label>
        {#if models.length}<label>Mô hình AI<select class="field" value={task.model} onchange={(e) => assign({ model: e.target.value })}><option value="">Tự chọn</option>{#each models as m}<option>{m}</option>{/each}</select></label>{/if}
      </div>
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

    <div class="pane" bind:this={pane} onscroll={() => (stick = pane.scrollHeight - pane.scrollTop - pane.clientHeight < 60)}>
      {#if tab === 'log'}
        {#if !run}<p class="dim">Chưa ai bắt đầu việc này. {task.status === 'blocked' ? '' : task.waiting}</p>{/if}
        {#if store.log.more}<button class="btn small quiet" onclick={() => store.olderLog()}>Phần trước đó</button>{/if}
        {#each entries as e (e.seq)}
          {#if e.kind === 'text'}<div class="say"><Md text={e.text} /></div>
          {:else if e.kind === 'thinking'}<details class="th"><summary>Suy nghĩ</summary><p>{e.text}</p></details>
          {:else if e.kind === 'prompt'}<details class="th"><summary>Yêu cầu đã gửi</summary><pre>{e.text}</pre></details>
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
            <h3>Điều cần sửa</h3>
            {#each r.findings as f}
              <div class="find">
                <span style:color={SEV[f.severity]?.[1]}>{SEV[f.severity]?.[0] ?? f.severity}</span>
                <div><b>{f.title}</b>{#if f.file}<code>{f.file}{f.line ? `:${f.line}` : ''}</code>{/if}<Md text={f.detail} /></div>
              </div>
            {/each}
          {/if}
          {#if r.evidence.length}<h3>Bằng chứng</h3><ul>{#each r.evidence as e}<li>{e}</li>{/each}</ul>{/if}
          {#if r.learnings.length}<h3>Điều rút ra</h3><ul>{#each r.learnings as l}<li>{l.note}</li>{/each}</ul>{/if}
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
        {#if run.usage.input_tokens + run.usage.output_tokens}<span title="Token là đơn vị các hãng AI dùng để tính lượng chữ: {count(run.usage.input_tokens)} đọc vào, {count(run.usage.output_tokens)} viết ra, {count(run.usage.cached_tokens)} dùng lại">{count(run.usage.input_tokens + run.usage.output_tokens)} token</span>{/if}
        <span>{harness(run.harness).name}{run.used_model || run.model ? `, ${run.used_model || run.model}` : ''}</span>
      </footer>
    {/if}
  </aside>
{/if}

<style>
  aside { position: absolute; right: 0; top: 0; bottom: 0; width: min(40rem, 100%); background: var(--panel); border-left: 1px solid var(--line2); box-shadow: -1.5rem 0 3rem var(--shade); display: flex; flex-direction: column; animation: slide 0.32s var(--ease); z-index: 5; }
  @keyframes slide { from { transform: translateX(2.5rem); opacity: 0; } }
  header { display: flex; align-items: center; gap: 1rem; padding: 0.9rem 0.6rem 0.7rem 1.2rem; }
  b { font-weight: 600; }
  header b { display: block; font-size: 1.08rem; line-height: 1.35; }
  header small { display: block; color: var(--dim); font-size: 0.89rem; }
  .stuck { margin: 0 1.2rem 0.8rem; padding: 0.9rem 1rem; border-radius: 0.8rem; background: var(--bad-soft); display: grid; gap: 0.7rem; overflow-wrap: anywhere; font-size: 0.95rem; }
  .who { display: flex; flex-wrap: wrap; gap: 0.7rem; padding: 0 1.2rem 0.8rem; }
  .who label { flex: 1; min-width: 9rem; display: grid; gap: 0.2rem; font-size: 0.86rem; color: var(--dim); }
  .who select { color: var(--text); font-size: 0.95rem; }
  .runs { display: flex; flex-wrap: wrap; gap: 0.35rem; padding: 0 1.2rem 0.6rem; }
  .runs button { display: flex; align-items: center; gap: 0.45rem; font-size: 0.86rem; padding: 0.15rem 0.7rem; border-radius: 0.5rem; border: 1px solid var(--line); color: var(--soft); }
  .runs button.on { border-color: var(--line2); background: var(--raise); color: var(--text); }
  .runs i { width: 0.45rem; height: 0.45rem; border-radius: 50%; }
  .tabs { display: flex; gap: 1.4rem; padding: 0 1.2rem; border-bottom: 1px solid var(--line); }
  .tabs button { padding: 0.5rem 0; color: var(--dim); font-weight: 500; }
  .tabs button:hover { color: var(--soft); }
  .tabs button.on { color: var(--text); font-weight: 600; box-shadow: inset 0 -2.5px 0 var(--you); }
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
  time { color: var(--dim); font-size: 0.82rem; }
  .tool pre, .th pre { white-space: pre-wrap; margin: 0.25rem 0 0.6rem 1.1rem; padding: 0.65rem 0.8rem; background: var(--bg); border-radius: 0.6rem; max-height: 22rem; overflow: auto; font-size: 0.82rem; color: var(--soft); }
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
  footer { display: flex; flex-wrap: wrap; gap: 0.2rem 1.1rem; padding: 0.6rem 1.2rem; border-top: 1px solid var(--line); color: var(--dim); font-size: 0.86rem; }
</style>
