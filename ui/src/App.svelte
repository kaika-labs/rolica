<script>
  import Chat from './Chat.svelte'
  import Drawer from './Drawer.svelte'
  import Flow from './Flow.svelte'
  import Icon from './Icon.svelte'
  import Pages from './Pages.svelte'
  import Review from './Review.svelte'
  import Timeline from './Timeline.svelte'
  import { WINDOWS, clock, count, harness, missionState } from './lib.js'
  import { act, store } from './store.svelte.js'

  let v = $derived(store.view)
  let mission = $derived(store.mission[v.mission])
  let missions = $derived(store.missions(v.project))
  let tasks = $derived(mission ? store.tasks(mission.id) : [])
  let agents = $derived(Object.values(store.run).filter((r) => r.status === 'running').length)
  let waiting = $derived(store.projects.reduce((n, p) => n + store.waiting(p.id), 0))
  let clis = $derived(Object.values(store.harness).filter((h) => h.installed && h.status !== 'disabled'))
  let spent = $derived(Object.values(store.run).filter((r) => r.mission === v.mission && r.task).reduce((n, r) => n + r.usage.input_tokens + r.usage.output_tokens, 0))
  let adding = $state(false)
  let stopping = $state(false)
  let loading = $state(false)

  $effect(() => {
    document.title = waiting ? `(${waiting}) Rolica` : 'Rolica'
  })
  $effect(() => {
    v.mission
    stopping = false
  })
  const progress = (m) => {
    const t = store.tasks(m.id)
    return t.length ? t.filter((x) => ['done', 'cancelled'].includes(x.status)).length / t.length : 0
  }
  async function older() {
    loading = true
    await store.olderMissions(v.project).catch((e) => store.toast(e.message))
    loading = false
  }
  async function add(e) {
    e.preventDefault()
    const p = await act('/api/projects', { path: e.target.path.value })
    if (p) {
      adding = false
      store.project = { ...store.project, [p.id]: p }
      store.openProject(p.id)
    }
  }
  const PAGES = [['roles', 'Vai trò', 'role'], ['context', 'Ngữ cảnh', 'context'], ['system', 'Hệ thống', 'system']]
  const focus = (n) => n.focus()
</script>

{#if store.denied}
  <div class="gate"><p>{store.denied}</p></div>
{:else if store.ready}
  <div class="app" inert={!!v.review}>
    <nav class="rail">
      <div class="brand"><img src="/icon.svg" alt="" width="26" height="26" /><b>Rolica</b><span class="dim num">{agents ? `${agents} agent` : ''}</span></div>
      <div class="list">
        {#each store.projects as p (p.id)}
          {@const n = store.waiting(p.id)}
          <div class="prj" class:on={p.id === v.project}>
            <button class="row" onclick={() => store.openProject(p.id)}>
              <span class="cut">{p.name}</span>{#if n}<span class="badge num" title="Đang chờ bạn">{n}</span>{/if}
            </button>
            {#if p.id === v.project}
              <button class="gear" onclick={() => (v.page = 'project')} aria-label="Cài đặt {p.name}"><Icon name="system" size={14} /></button>
            {/if}
          </div>
          {#if p.id === v.project}
            {#each missions as m (m.id)}
              {@const s = missionState(m)}
              <button class="mis" class:on={m.id === v.mission && v.page === 'work'} onclick={() => store.openMission(m.id)} title={s.text}>
                <i style:--p="{progress(m) * 360}deg" style:--c={s.color}></i><span class="cut">{m.title}</span>
              </button>
            {/each}
            {#if store.older[p.id]}
              <button class="mis more" disabled={loading} onclick={older} title="Tải thêm nhiệm vụ cũ"><Icon name="more" size={13} /><span class="cut">Nhiệm vụ cũ hơn</span></button>
            {/if}
          {/if}
        {/each}
        {#if adding}
          <form onsubmit={add}><input name="path" class="field" {@attach focus} placeholder="~/duong/dan/repo" autocomplete="off" aria-label="Đường dẫn repo" onkeydown={(e) => e.key === 'Escape' && (adding = false)} /></form>
        {:else}
          <button class="row add" onclick={() => (adding = true)}><Icon name="plus" size={14} />Thêm dự án</button>
        {/if}
      </div>
      <div class="pages">
        {#each PAGES as [k, name, icon]}
          <button class="row" class:on={v.page === k} onclick={() => (v.page = k)}><Icon name={icon} size={15} />{name}</button>
        {/each}
      </div>
    </nav>

    <main>
      <header>
        {#if v.page === 'work' && mission}
          {@const s = missionState(mission)}
          <div class="cut what"><h1 class="cut">{mission.title}</h1><small class="cut" style:color={s.color}>{s.text}<span class="dim num">{' · '}{tasks.filter((t) => t.status === 'done').length}/{tasks.length} việc{spent ? ` · ${count(spent)} token` : ''}</span></small></div>
          {#if ['running', 'wrapping_up'].includes(mission.status)}
            <button class="btn quiet" onclick={() => act(`/api/missions/${mission.id}/${mission.paused ? 'resume' : 'pause'}`)}><Icon name={mission.paused ? 'play' : 'pause'} size={14} />{mission.paused ? 'Tiếp tục' : 'Tạm dừng'}</button>
          {/if}
          {#if ['running', 'wrapping_up', 'in_review'].includes(mission.status)}
            <button class="btn quiet" class:danger={stopping} onclick={() => (stopping ? act(`/api/missions/${mission.id}/cancel`) : (stopping = true))} onblur={() => (stopping = false)}>{stopping ? 'Bấm lần nữa để huỷ' : 'Huỷ'}</button>
          {/if}
          {#if mission.review_commit}<button class="btn {mission.status === 'in_review' && !mission.changes_requested ? 'main' : ''}" onclick={() => (v.review = mission.id)}>Review</button>{/if}
        {:else}<div class="what"></div>{/if}
        <div class="quota">
          {#each clis as h (h.name)}
            {@const x = harness(h.name)}
            <button onclick={() => (v.page = 'system')} class:out={['limited', 'login'].includes(h.status)} title={`${x.name}: ${h.status === 'login' ? 'cần đăng nhập' : h.status === 'limited' ? `hết hạn mức đến ${clock(h.until)}` : h.windows.map((w) => `${WINDOWS[w.name] ?? w.name} đã dùng ${Math.round(w.used_percent)}%`).join(', ') || 'sẵn sàng'}`} aria-label="Hạn mức {x.name}">
              <span class="ring" style:--c={x.color} style:--p="{Math.min(100, Math.max(0, ...h.windows.map((w) => w.used_percent))) * 3.6}deg"><b>{x.mark}</b></span>
            </button>
          {/each}
        </div>
      </header>
      <div class="stage">
        {#if v.page !== 'work'}<Pages />
        {:else if mission}
          <div class="work"><div class="canvas"><Flow {mission} /></div><Timeline {mission} /></div>
          <Drawer />
        {:else}
          <div class="empty">
            {#if v.project}<p>Chưa có nhiệm vụ nào. Nhắn cho leader ở khung bên phải để bắt đầu.</p>
            {:else}<p>Thêm một repo Git để bắt đầu, hoặc chạy <code>rolica add</code> trong thư mục dự án.</p><button class="btn main" onclick={() => (adding = true)}>Thêm dự án</button>{/if}
          </div>
        {/if}
      </div>
    </main>
    <Chat />
  </div>
  {#if v.review}<Review />{/if}
{/if}

{#if !store.online && !store.denied}
  <div class="lost" class:first={!store.ready} role="status">{store.ready ? 'Mất kết nối với Rolica, đang nối lại…' : 'Chưa kết nối được với Rolica, đang thử lại…'}</div>
{/if}
<div class="toasts" role="status">
  {#each store.toasts as t (t.id)}<button class:bad={t.bad} onclick={() => (store.toasts = store.toasts.filter((x) => x !== t))}>{t.text}</button>{/each}
</div>

<style>
  .app { height: 100%; display: grid; grid-template-columns: 224px minmax(0, 1fr) clamp(330px, 27vw, 430px); }
  .rail { display: flex; flex-direction: column; background: var(--panel); border-right: 1px solid var(--line); min-height: 0; }
  .brand { height: 56px; display: flex; align-items: center; gap: 10px; padding: 0 16px; flex: none; }
  .brand b { font-weight: 680; font-size: 15px; letter-spacing: -0.01em; flex: 1; }
  .brand .dim { font-size: 12px; }
  .list { flex: 1; overflow-y: auto; padding: 6px 8px; }
  .pages { padding: 8px; border-top: 1px solid var(--line); }
  .row, .mis { display: flex; align-items: center; gap: 9px; width: 100%; min-height: 31px; padding: 0 9px; border-radius: 7px; color: var(--soft); transition: background 0.12s; }
  .row:hover, .mis:hover { background: var(--raise); }
  .pages .on, .mis.on { background: var(--lift); color: var(--text); }
  .prj { display: flex; align-items: center; margin-top: 4px; }
  .prj .row { flex: 1; min-width: 0; font-weight: 600; }
  .prj .row .cut { flex: 1; }
  .prj.on .row { color: var(--text); }
  .gear { padding: 7px; color: var(--dim); border-radius: 7px; }
  .gear:hover { color: var(--text); background: var(--raise); }
  .badge { min-width: 18px; height: 18px; border-radius: 9px; padding: 0 5px; background: var(--you); color: #241703; font-size: 11px; font-weight: 700; display: grid; place-items: center; }
  .mis { font-size: 12.5px; padding-left: 13px; }
  .mis i { width: 11px; height: 11px; border-radius: 50%; flex: none; background: conic-gradient(var(--c) var(--p), color-mix(in srgb, var(--c) 28%, transparent) 0); }
  .more { color: var(--dim); }
  .add { color: var(--dim); margin-top: 6px; }
  form { padding: 6px 2px; }
  main { display: flex; flex-direction: column; min-width: 0; min-height: 0; border-right: 1px solid var(--line); }
  header { height: 56px; flex: none; display: flex; align-items: center; gap: 6px; padding: 0 14px 0 20px; border-bottom: 1px solid var(--line); }
  .what { flex: 1; line-height: 1.35; }
  h1 { font-weight: 650; font-size: 15px; }
  small { font-size: 12px; display: block; }
  .quota { display: flex; gap: 5px; margin-left: 8px; }
  .ring { width: 28px; height: 28px; border-radius: 50%; display: grid; place-items: center; background: conic-gradient(var(--c) var(--p), var(--line2) 0); }
  .ring b { width: 23px; height: 23px; border-radius: 50%; background: var(--bg); display: grid; place-items: center; font-size: 11px; color: var(--c); }
  .out .ring { background: var(--bad); }
  .out b { opacity: 0.6; }
  .stage { flex: 1; min-height: 0; position: relative; overflow: hidden; }
  .work { height: 100%; display: flex; flex-direction: column; }
  .canvas { flex: 1; min-height: 0; }
  .empty, .gate { height: 100%; display: grid; place-content: center; justify-items: center; gap: 16px; color: var(--soft); text-align: center; padding: 30px; }
  .lost { position: fixed; top: 0; left: 50%; transform: translateX(-50%); background: var(--bad); color: #2a0d08; font-weight: 600; padding: 5px 16px; border-radius: 0 0 9px 9px; z-index: 60; }
  /* An ordinary start is faster than this, and should not flash a warning. */
  .lost.first { animation: appear 0.2s 1.5s backwards; }
  @keyframes appear { from { opacity: 0; } }
  .toasts { position: fixed; left: 50%; bottom: 26px; transform: translateX(-50%); display: grid; gap: 8px; z-index: 50; width: min(560px, 90vw); justify-items: center; }
  .toasts button { background: var(--lift); border: 1px solid var(--line2); border-radius: 10px; padding: 9px 15px; box-shadow: 0 12px 34px rgb(0 0 0 / 0.5); animation: pop 0.3s var(--ease); overflow-wrap: anywhere; }
  .toasts .bad { border-color: var(--bad); }
  @keyframes pop { from { opacity: 0; transform: translateY(12px); } }
  @media (max-width: 1080px) { .app { grid-template-columns: 180px minmax(0, 1fr) 320px; } }
  /* Half a screen: names give way to icons, the leader moves below the flow. */
  @media (max-width: 860px) {
    .app { grid-template: minmax(0, 1.1fr) minmax(0, 1fr) / 52px minmax(0, 1fr); }
    .rail { grid-row: 1 / 3; }
    .rail b, .rail .dim, .rail .gear { display: none; }
    .brand, .list, .pages { padding-inline: 8px; justify-content: center; }
    .row, .mis { font-size: 0; gap: 0; justify-content: center; padding: 0; }
    .prj .row { font-size: 11px; }
    .badge { display: none; }
    main { border-right: 0; border-bottom: 1px solid var(--line); }
    header { padding-inline: 14px 10px; }
  }
</style>
