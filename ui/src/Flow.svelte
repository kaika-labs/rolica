<script>
  import { untrack } from 'svelte'
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  import { tr } from './lang.svelte.js'
  import { END, ENDH, H, W, along, layout } from './layout.js'
  import { TASK, missionState, plain, span } from './lib.js'
  import { look } from './look.svelte.js'
  import { store } from './store.svelte.js'

  /** `inset`: how much of the bottom is covered. */
  let { mission, inset = 0 } = $props()

  let tasks = $derived(store.tasks(mission.id))
  let shape = $derived(tasks.map((t) => `${t.id}:${t.key}:${t.depends_on.join(',')}`).join('|'))

  let box = $state({ w: 0, h: 0 })
  let graph = $derived.by(() => {
    shape
    const all = untrack(() => tasks)
    // Whichever way the cards come out larger.
    const [across, down] = [layout(all), layout(all, true)]
    const room = (g) => Math.min(box.w / (g.width + 56), box.h / (g.height + 56))
    return box.w && room(down) > room(across) * 1.1 ? down : across
  })
  const centre = (e) => [e.x + END / 2, e.y + ENDH / 2]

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
  let user = $state(null)
  /** Where to look when not everything fits: the open task, else the work in progress. */
  let focus = $derived.by(() => {
    const sel = graph.pos.get(store.view.task)
    if (sel) return [sel.x + W / 2, sel.y + H / 2]
    const hot = tasks.filter((t) => ['running', 'integrating', 'blocked'].includes(t.status)).map((t) => graph.pos.get(t.id)).filter(Boolean)
    if (!hot.length) return mission.review ? centre(graph.end) : mission.approved_version ? [graph.width / 2, graph.height / 2] : centre(graph.start)
    const mean = (k) => hot.reduce((n, p) => n + p[k], 0) / hot.length
    return [mean('x') + W / 2, mean('y') + H / 2]
  })
  let fit = $derived.by(() => {
    if (!box.w) return { x: 0, y: 0, k: 1 }
    const pad = 28
    const h = Math.max(200, box.h - inset)
    const w = store.view.task ? Math.max(300, box.w - Math.min((look.panes.step ?? 40) * look.rem, box.w)) : box.w
    // While agents work their cards must be readable; a finished graph is better seen whole.
    const least = store.view.task || tasks.some((t) => ['running', 'integrating', 'blocked'].includes(t.status)) ? 0.72 : 0.5
    const large = (0.92 * look.size) / 100
    const k = Math.min(1.08 * large, Math.max(least * large, Math.min((w - 2 * pad) / graph.width, (h - 2 * pad) / graph.height)))
    const place = (size, view, f) => (size * k + 2 * pad <= view ? (view - size * k) / 2 : Math.min(pad, Math.max(view - size * k - pad, view / 2 - f * k)))
    return { k, x: place(graph.width, w, focus[0]), y: place(graph.height, h, focus[1]) }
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
  /** The team's colours in the theme of the moment, as numbers for the canvas. */
  const dark = matchMedia('(prefers-color-scheme: dark)')
  let night = $state(dark.matches)
  $effect(() => {
    const f = () => (night = dark.matches)
    dark.addEventListener('change', f)
    return () => dark.removeEventListener('change', f)
  })
  let ink = $derived((look.theme === 'auto' ? night : look.theme === 'dark') ? { run: '79,211,195', ok: '123,207,150', bad: '255,138,120' } : { run: '10,130,118', ok: '29,124,69', bad: '191,51,36' })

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
      for (const e of live) dots.push({ p: e.parts, at: now + Math.random() * 500, ms: 1200 + 500 * e.parts.length + Math.random() * 500, color: ink.run, r: 2.4 })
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
        if (o.status !== 'done' && t.status === 'done') burst(graph.edges.filter((e) => e.from === t.id), ink.ok)
        if (t.gate && t.rounds > o.rounds) burst(graph.edges.filter((e) => e.to === t.id), ink.bad, true)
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
    if (t.status === 'running') return r?.activity || tr`start`
    if (t.waiting) return t.waiting
    if (t.status === 'integrating') return tr`merged into the common result`
    if (t.status === 'done') return plain(t.report?.summary_local || t.report?.summary) || tr`Done`
    if (t.feedback.length) return tr`done again after comments`
    const left = t.depends_on.filter((k) => !settled(tasks.find((x) => x.key === k)))
    return mission.approved_version && left.length ? tr`waits for ${left.length} other {0:task|tasks}` : plain(t.about || t.brief)
  }
  /** What a member has just said to another, shown for a moment over its card. */
  let says = $derived.by(() => {
    const out = new Map()
    for (const n of Object.values(store.note)) if (n.mission === mission.id && store.now - new Date(n.at) < 9000) out.set(n.from, n)
    return out
  })
  let ms = $derived(missionState(mission))
  let leading = $derived(store.leaderRun(mission.chat))
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="flow" bind:clientWidth={box.w} bind:clientHeight={box.h} onwheel={wheel} onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up}>
  <div class="stage" class:glide={settledIn && !user} style:transform="translate({cam.x}px,{cam.y}px) scale({cam.k})">
    <svg width={graph.width} height={graph.height} aria-hidden="true">
      {#each graph.edges as e (e.id)}
        <path class={edgeState(e)} d={e.d} />
      {/each}
    </svg>

    <div class="end" class:busy={leading} style:transform="translate({graph.start.x}px,{graph.start.y}px)">
      <Avatar role="leader" size={34} busy={!!leading} />
      <span class="cut"><b>{tr`Leader`}</b><small class="cut">{leading ? leading.activity || tr`is thinking` : tr`coordinates`}</small></span>
    </div>

    {#each tasks as t (t.id)}
      {@const p = graph.pos.get(t.id)}
      {@const r = run(t)}
      {@const said = says.get(t.key)}
      {#if p}
        <button class="node {t.status}" class:sel={store.view.task === t.id} class:off={!seen(p) || mission.paused} style:transform="translate({p.x}px,{p.y}px)" onclick={() => (store.view.task = store.view.task === t.id ? '' : t.id)}>
          <span class="glow"></span>
          <span class="card">
            <Avatar role={t.role} size={38} cli={r?.harness ?? t.cli} />
            <span class="txt">
              <span class="title">{t.title}</span>
              <span class="line cut">{line(t, r)}</span>
              <span class="foot num">
                <b style:color={TASK[t.status].color}>{t.gate && t.report?.verdict === 'pass' && t.status === 'done' ? tr`Passed` : TASK[t.status].text}</b>
                {#if t.rounds}<span title={tr`Times it had to be done again`}>{tr`round ${t.rounds + 1}`}</span>{/if}
                <span class="role cut">{store.role(t.role)?.title ?? t.role}</span>
                {#if r}<span>{span((r.ended ? new Date(r.ended) : store.now) - new Date(r.started))}</span>{/if}
              </span>
            </span>
          </span>
          {#if said}<span class="bubble">{said.text}</span>{/if}
        </button>
      {/if}
    {/each}

    <button class="end" class:on={ms.yours && mission.status === 'in_review'} disabled={!mission.review} style:transform="translate({graph.end.x}px,{graph.end.y}px)" onclick={() => (store.view.review = mission.id)}>
      <span class="ico" style:color={ms.color}><Icon name={mission.status === 'merged' ? 'check' : 'you'} size={22} /></span>
      <span class="cut"><b>{mission.status === 'merged' ? tr`Taken` : tr`You look`}</b><small class="cut">{tr`at the result`}</small></span>
    </button>
  </div>
  <canvas bind:this={canvas}></canvas>
  {#if user}
    <button class="btn small refit" onclick={() => (user = null)}><Icon name="fit" size={16} />{tr`Fit to window`}</button>
  {/if}
</div>

<style>
  .flow { position: relative; overflow: hidden; height: 100%; touch-action: none; cursor: grab; background: radial-gradient(circle at 1px 1px, var(--line) 1px, transparent 1.6px) 0 0 / 26px 26px; }
  .flow:active { cursor: grabbing; }
  canvas { position: absolute; inset: 0; width: 100%; height: 100%; pointer-events: none; }
  .stage { position: absolute; transform-origin: 0 0; will-change: transform; font-size: 15px; --unit: 16px; }
  .stage.glide { transition: transform 0.6s var(--ease); }
  svg { position: absolute; overflow: visible; }
  path { fill: none; stroke: color-mix(in srgb, var(--dim) 55%, transparent); stroke-width: 1.8; transition: stroke 0.5s; }
  path.idle { stroke-dasharray: 3 6; opacity: 0.8; }
  path.live { stroke: color-mix(in srgb, var(--run) 50%, transparent); }
  path.done { stroke: color-mix(in srgb, var(--ok) 50%, transparent); }

  .node { position: absolute; width: 288px; height: 112px; border-radius: 16px; transition: transform 0.6s var(--ease), opacity 0.4s; animation: enter 0.5s var(--ease) backwards; }
  @keyframes enter { from { opacity: 0; scale: 0.92; } }
  .card { position: absolute; inset: 1.5px; border: 0; border-radius: 14.5px; padding: 12px 14px 10px; display: flex; gap: 13px; box-shadow: 0 6px 20px var(--shade); transition: background 0.2s; }
  .node:hover .card { background: var(--raise); }
  .glow { position: absolute; inset: 0; border-radius: 16px; overflow: hidden; background: var(--line2); transition: background 0.4s; }
  .pending .glow { background: var(--line); }
  .done .glow { background: color-mix(in srgb, var(--ok) 50%, var(--line)); }
  .blocked .glow { background: var(--bad); }
  .sel .glow { background: var(--text); }
  /* Rotating a layer is done by the compositor, so many running nodes stay cheap. */
  .running .glow::before, .integrating .glow::before {
    content: ''; position: absolute; left: 50%; top: 50%; width: 320px; height: 320px; margin: -160px;
    background: conic-gradient(transparent 0 50%, var(--run) 88%, color-mix(in srgb, var(--run) 40%, white) 97%, transparent);
    animation: turn 2.6s linear infinite;
  }
  .off .glow::before { display: none; }
  @keyframes turn { to { transform: rotate(1turn); } }
  .cancelled { opacity: 0.45; }
  .txt { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .title { font-weight: 600; font-size: 15px; line-height: 1.3; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .line { font-size: 13px; color: var(--soft); margin-top: 2px; }
  .foot { display: flex; align-items: center; gap: 8px; font-size: 12.5px; color: var(--dim); margin-top: auto; white-space: nowrap; }
  .foot b { font-weight: 600; }
  .role { flex: 1; }
  .bubble { position: absolute; left: 20px; right: 20px; bottom: calc(100% + 8px); padding: 7px 12px; border-radius: 12px 12px 12px 3px; background: var(--text); color: var(--bg); font-size: 13px; line-height: 1.4; max-height: 62px; overflow: hidden; animation: pop 0.35s var(--ease); z-index: 2; }
  @keyframes pop { from { opacity: 0; transform: translateY(8px) scale(0.9); } }

  .end { position: absolute; width: 168px; height: 56px; border-radius: 28px; border: 1.5px solid var(--line2); background: var(--panel); display: flex; align-items: center; gap: 12px; padding: 0 14px; transition: transform 0.6s var(--ease), border-color 0.4s; }
  .end b { display: block; font-size: 14px; font-weight: 600; line-height: 1.3; }
  .end small { display: block; font-size: 12.5px; color: var(--dim); line-height: 1.3; }
  .end.busy { border-color: var(--run); }
  .end.on { border-color: var(--you); background: var(--you-soft); animation: call 1.8s ease-out infinite; }
  @keyframes call { from { box-shadow: 0 0 0 0 color-mix(in srgb, var(--you) 45%, transparent); } to { box-shadow: 0 0 0 14px transparent; } }
  .refit { position: absolute; right: 1rem; bottom: 0.9rem; }
</style>
