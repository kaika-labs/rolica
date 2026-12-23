<script>
  import { untrack } from 'svelte'
  import Icon from './Icon.svelte'
  import { H, W, along, layout } from './layout.js'
  import { TASK, count, harness, missionState, span } from './lib.js'
  import { store } from './store.svelte.js'

  let { mission } = $props()

  let tasks = $derived(store.tasks(mission.id))
  let shape = $derived(tasks.map((t) => `${t.id}:${t.key}:${t.depends_on.join(',')}`).join('|'))

  let graph = $derived.by(() => {
    shape
    return layout(untrack(() => tasks))
  })

  const settled = (t) => t && ['done', 'cancelled'].includes(t.status)
  function edgeState(e) {
    const from = e.from === 'start' ? null : store.task[e.from]
    const started = mission.approved_version > 0
    if (e.to === 'end') return settled(from) ? (mission.status === 'wrapping_up' && !mission.paused ? 'live' : 'done') : 'idle'
    const to = store.task[e.to]
    const open = from ? settled(from) : started
    if (!open) return 'idle'
    return ['running', 'integrating'].includes(to?.status) ? 'live' : settled(to) ? 'done' : 'open'
  }

  // ---- view: fits by itself until the user moves it -------------------------
  let box = $state({ w: 0, h: 0 })
  let user = $state(null)
  /** Where to look when not everything fits: the open task, else the work in progress. */
  let focus = $derived.by(() => {
    const sel = graph.pos.get(store.view.task)
    if (sel) return [sel.x + W / 2, sel.y + H / 2]
    const hot = tasks.filter((t) => ['running', 'integrating', 'blocked'].includes(t.status)).map((t) => graph.pos.get(t.id)).filter(Boolean)
    if (!hot.length) return mission.review_commit ? [graph.width, graph.mid] : mission.approved_version ? [graph.width / 2, graph.mid] : [0, graph.mid]
    const mean = (k) => hot.reduce((n, p) => n + p[k], 0) / hot.length
    return [mean('x') + W / 2, mean('y') + H / 2]
  })
  let fit = $derived.by(() => {
    if (!box.w) return { x: 0, y: 0, k: 1 }
    const pad = 28
    const w = store.view.task ? Math.max(300, box.w - Math.min(620, box.w)) : box.w
    // While agents work their cards must be readable; a finished graph is better seen whole.
    const least = store.view.task || tasks.some((t) => ['running', 'integrating', 'blocked'].includes(t.status)) ? 0.6 : 0.4
    const k = Math.min(1.08, Math.max(least, Math.min((w - 2 * pad) / graph.width, (box.h - 2 * pad) / graph.height)))
    const place = (size, view, f) => (size * k + 2 * pad <= view ? (view - size * k) / 2 : Math.min(pad, Math.max(view - size * k - pad, view / 2 - f * k)))
    return { k, x: place(graph.width, w, focus[0]), y: place(graph.height, box.h, focus[1]) }
  })
  let cam = $derived(user ?? fit)
  // Glide only after the first frame is in place; opening a mission should not fly in from a corner.
  let settledIn = $state(false)
  $effect(() => {
    mission.id
    if (!box.w) return
    settledIn = false
    const id = setTimeout(() => (settledIn = true), 80)
    return () => clearTimeout(id)
  })
  $effect(() => {
    mission.id
    user = null
  })
  function wheel(e) {
    e.preventDefault()
    if (!e.ctrlKey && !e.metaKey && Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
      user = { ...cam, x: cam.x - e.deltaX }
      return
    }
    const r = e.currentTarget.getBoundingClientRect()
    const k = Math.min(1.8, Math.max(0.25, cam.k * Math.exp(-e.deltaY * 0.0012)))
    const [px, py] = [e.clientX - r.left, e.clientY - r.top]
    user = { k, x: px - ((px - cam.x) * k) / cam.k, y: py - ((py - cam.y) * k) / cam.k }
  }
  let drag
  function down(e) {
    if (e.button || e.target.closest('button')) return
    drag = { x: e.clientX - cam.x, y: e.clientY - cam.y }
    e.currentTarget.setPointerCapture(e.pointerId)
  }
  const move = (e) => drag && (user = { ...cam, x: e.clientX - drag.x, y: e.clientY - drag.y })
  const up = () => (drag = null)

  // ---- particles: work travelling along the lines ----------------------------
  let canvas = $state()
  let dots = []
  let frame = 0
  const still = matchMedia('(prefers-reduced-motion: reduce)').matches
  let live = $derived(graph.edges.filter((e) => edgeState(e) === 'live'))
  let next = 0

  function paint(now) {
    frame = 0
    if (!canvas) return
    const c = canvas.getContext('2d')
    const r = devicePixelRatio || 1
    if (canvas.width !== Math.round(box.w * r) || canvas.height !== Math.round(box.h * r)) {
      canvas.width = Math.round(box.w * r)
      canvas.height = Math.round(box.h * r)
    }
    c.setTransform(1, 0, 0, 1, 0, 0)
    c.clearRect(0, 0, canvas.width, canvas.height)
    if (live.length && now > next) {
      for (const e of live) dots.push({ p: e.parts, at: now + Math.random() * 500, ms: 1200 + 500 * e.parts.length + Math.random() * 500, color: '85,208,194', r: 2 })
      // The more lines, the sparser each: the picture stays calm and cheap.
      next = now + Math.max(620, live.length * 90)
    }
    dots = dots.filter((d) => now - d.at < d.ms)
    c.setTransform(cam.k * r, 0, 0, cam.k * r, cam.x * r, cam.y * r)
    const [left, top] = [-cam.x / cam.k - 8, -cam.y / cam.k - 8]
    const [right, bottom] = [left + box.w / cam.k + 16, top + box.h / cam.k + 16]
    for (const d of dots) {
      const t = (now - d.at) / d.ms
      if (t < 0) continue
      const [hx, hy] = along(d.p, d.back ? 1 - t : t)
      if (hx < left || hx > right || hy < top || hy > bottom) continue
      for (let i = 0; i < 6; i++) {
        const s = t - i * 0.018
        if (s < 0) break
        const [x, y] = along(d.p, d.back ? 1 - s : s)
        c.fillStyle = `rgba(${d.color},${(1 - i / 6) * Math.min(1, t * 8, (1 - t) * 8)})`
        c.beginPath()
        c.arc(x, y, d.r * (1 - i * 0.11), 0, 7)
        c.fill()
      }
    }
    if (live.length || dots.length) wake()
  }
  function wake() {
    if (!frame && !still && !document.hidden) frame = requestAnimationFrame(paint)
  }
  function burst(edges, color, back) {
    if (still || document.hidden) return
    const now = performance.now()
    for (const e of edges) for (let i = 0; i < 7; i++) dots.push({ p: e.parts, at: now + i * 70, ms: 600 + 300 * e.parts.length, color, r: 3, back })
    wake()
  }
  $effect(() => {
    live
    cam
    box
    wake()
  })
  $effect(() => {
    document.addEventListener('visibilitychange', wake)
    return () => {
      document.removeEventListener('visibilitychange', wake)
      cancelAnimationFrame(frame)
      frame = 0
    }
  })

  // Finished work flows on; rejected work flows back.
  let before = new Map()
  $effect(() => {
    const seen = new Map(tasks.map((t) => [t.id, t]))
    untrack(() => {
      for (const t of tasks) {
        const o = before.get(t.id)
        if (!o) continue
        if (o.status !== 'done' && t.status === 'done') burst(graph.edges.filter((e) => e.from === t.id), '127,202,148')
        if (t.gate && t.rounds > o.rounds) burst(graph.edges.filter((e) => e.to === t.id), '244,124,107', true)
      }
    })
    before = seen
  })

  /** Cards out of sight need no moving light. */
  const seen = (p) => {
    const [x, y] = [p.x * cam.k + cam.x, p.y * cam.k + cam.y]
    return x + W * cam.k > 0 && x < box.w && y + H * cam.k > 0 && y < box.h
  }
  const run = (t) => store.runs(t.id).at(-1)
  function line(t, r) {
    if (t.status === 'running') return r?.activity || 'bắt đầu'
    if (t.status === 'integrating') return t.waiting || 'gộp vào nhiệm vụ'
    if (t.status === 'done') return t.report?.summary?.replace(/[*#`]/g, '') || 'Xong'
    if (t.waiting) return t.waiting
    if (t.feedback.length) return 'làm lại theo góp ý'
    const left = t.depends_on.filter((k) => !settled(tasks.find((x) => x.key === k)))
    return mission.approved_version && left.length ? `sau ${left.length} việc khác` : t.brief.replace(/[*#`]/g, '')
  }
  let ms = $derived(missionState(mission))
  let leading = $derived(store.leaderRun(mission.project))
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="flow" bind:clientWidth={box.w} bind:clientHeight={box.h} onwheel={wheel} onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up}>
  <div class="stage" class:glide={settledIn && !user} style:transform="translate({cam.x}px,{cam.y}px) scale({cam.k})">
    <svg width={graph.width} height={graph.height} aria-hidden="true">
      {#each graph.edges as e (e.id)}
        <path class={edgeState(e)} d={e.d} />
      {/each}
    </svg>

    <div class="end" class:on={leading} style:transform="translate(0,{graph.mid - 24}px)">
      <span class="ico" style:color="var(--you)"><Icon name="leader" /></span>
      <span class="cut"><b>Leader</b><small class="cut">{leading ? leading.activity || 'đang nghĩ' : 'điều phối'}</small></span>
    </div>

    {#each tasks as t (t.id)}
      {@const p = graph.pos.get(t.id)}
      {@const r = run(t)}
      {@const h = harness(r?.harness)}
      {#if p}
        <button class="node {t.status}" class:sel={store.view.task === t.id} class:off={!seen(p)} style:transform="translate({p.x}px,{p.y}px)" onclick={() => (store.view.task = store.view.task === t.id ? '' : t.id)}>
          <span class="glow"></span>
          <span class="card">
            <span class="top">
              <span class="ico"><Icon name={t.role} size={15} /></span>
              <span class="role cut">{store.role(t.role)?.title ?? t.role}</span>
              {#if r}
                <span class="cli" style:--c={h.color} title={h.name}>{h.mark}</span>
              {/if}
            </span>
            <span class="title cut">{t.title}</span>
            <span class="line cut">{line(t, r)}</span>
            <span class="foot num">
              <span style:color={TASK[t.status].color}>{TASK[t.status].text}</span>
              {#if t.gate && t.report?.verdict && t.status === 'done'}<span style:color="var(--ok)">đạt</span>{/if}
              {#if t.rounds}<span title="Số lần phải làm lại">lần {t.rounds + 1}</span>{/if}
              <span class="grow"></span>
              {#if r}
                <span>{span((r.ended ? new Date(r.ended) : store.now) - new Date(r.started))}</span>
                {#if r.usage.output_tokens}<span>{count(r.usage.input_tokens + r.usage.output_tokens)}</span>{/if}
              {/if}
            </span>
          </span>
        </button>
      {/if}
    {/each}

    <button class="end" class:on={mission.status === 'in_review' && !mission.changes_requested} disabled={!mission.review_commit} style:transform="translate({graph.right}px,{graph.mid - 24}px)" onclick={() => (store.view.review = mission.id)}>
      <span class="ico" style:color={ms.color}><Icon name={mission.status === 'merged' ? 'merge' : 'you'} /></span>
      <span class="cut"><b>{mission.status === 'merged' ? 'Đã merge' : 'Bạn review'}</b><small class="cut">{store.project[mission.project]?.base_branch}</small></span>
    </button>
  </div>
  <canvas bind:this={canvas}></canvas>
  {#if user}
    <button class="btn quiet refit" onclick={() => (user = null)}><Icon name="fit" size={14} />Vừa khung</button>
  {/if}
</div>

<style>
  .flow { position: relative; overflow: hidden; height: 100%; touch-action: none; cursor: grab; background: radial-gradient(circle at 1px 1px, #1e2124 1px, transparent 1.5px) 0 0 / 26px 26px; }
  .flow:active { cursor: grabbing; }
  canvas { position: absolute; inset: 0; width: 100%; height: 100%; pointer-events: none; }
  .stage { position: absolute; transform-origin: 0 0; will-change: transform; }
  .stage.glide { transition: transform 0.6s var(--ease); }
  svg { position: absolute; overflow: visible; }
  path { fill: none; stroke: var(--line2); stroke-width: 1.5; transition: stroke 0.5s; }
  path.idle { stroke: var(--line); stroke-dasharray: 3 5; }
  path.live { stroke: rgb(85 208 194 / 0.45); }
  path.done { stroke: rgb(127 202 148 / 0.4); }

  .node { position: absolute; width: 236px; height: 92px; border-radius: 12px; transition: transform 0.6s var(--ease), opacity 0.4s; animation: enter 0.5s var(--ease) backwards; }
  @keyframes enter { from { opacity: 0; scale: 0.92; } }
  .card { position: absolute; inset: 1px; border-radius: 11px; background: var(--panel); padding: 9px 12px 8px; display: grid; grid-template-rows: 18px 20px 1fr auto; box-shadow: 0 6px 20px rgb(0 0 0 / 0.28); transition: background 0.2s; }
  .node:hover .card { background: var(--raise); }
  .glow { position: absolute; inset: 0; border-radius: 12px; overflow: hidden; background: var(--line2); transition: background 0.4s; }
  .pending .glow { background: var(--line); }
  .done .glow { background: rgb(127 202 148 / 0.42); }
  .blocked .glow { background: var(--bad); }
  .sel .glow { background: var(--you); }
  /* Rotating a layer is done by the compositor, so many running nodes stay cheap. */
  .running .glow::before, .integrating .glow::before {
    content: ''; position: absolute; left: 50%; top: 50%; width: 260px; height: 260px; margin: -130px;
    background: conic-gradient(transparent 0 55%, var(--run) 88%, #d6fff9 97%, transparent);
    animation: turn 2.6s linear infinite;
  }
  .off .glow::before { display: none; }
  @keyframes turn { to { transform: rotate(1turn); } }
  .pending .card { background: #131416; }
  .cancelled { opacity: 0.45; }
  .top, .foot { display: flex; align-items: center; gap: 7px; }
  .ico { color: var(--dim); display: grid; }
  .running .ico, .integrating .ico { color: var(--run); }
  .done .ico { color: var(--ok); }
  .blocked .ico { color: var(--bad); }
  .role { font-size: 11.5px; color: var(--dim); flex: 1; }
  .cli { width: 17px; height: 17px; border-radius: 5px; display: grid; place-items: center; font-size: 10px; font-weight: 700; color: var(--c); background: color-mix(in srgb, var(--c) 16%, transparent); }
  .title { font-weight: 600; font-size: 13.5px; }
  .line { font-size: 11.5px; color: var(--soft); }
  .foot { font-size: 11px; color: var(--dim); }
  .grow { flex: 1; }

  .end { position: absolute; width: 138px; height: 48px; border-radius: 24px; border: 1px solid var(--line2); background: var(--panel); display: flex; align-items: center; gap: 9px; padding: 0 15px; transition: transform 0.6s var(--ease), border-color 0.4s, box-shadow 0.4s; }
  .end:disabled { opacity: 1; }
  .end b { display: block; font-size: 12.5px; font-weight: 600; line-height: 1.25; }
  .end small { display: block; font-size: 11px; color: var(--dim); line-height: 1.3; }
  .end.on { border-color: var(--you); }
  button.end.on { animation: call 1.8s ease-out infinite; }
  @keyframes call { from { box-shadow: 0 0 0 0 rgb(255 180 84 / 0.4); } to { box-shadow: 0 0 0 13px rgb(255 180 84 / 0); } }
  .refit { position: absolute; right: 12px; bottom: 10px; }
</style>
