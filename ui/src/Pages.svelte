<script>
  import Icon from './Icon.svelte'
  import Md from './Md.svelte'
  import { ACCESS, WINDOWS, clock, harness } from './lib.js'
  import { act, get, store } from './store.svelte.js'

  let page = $derived(store.view.page)
  let project = $derived(store.project[store.view.project])
  let role = $state('')
  let chosen = $derived(store.role(role) ?? store.roles[0])
  let notes = $state.raw(null)
  let note = $state('')
  let app = $state('')
  let form = $state({})

  $effect(() => {
    if (page === 'context' && project) {
      notes = null
      app = store.meta.app_context ?? ''
      get(`/api/projects/${project.id}/context`).then((r) => (notes = r.notes), (e) => ((notes = []), store.toast(e.message)))
    }
  })
  $effect(() => {
    if (page === 'project' && project) form = { name: project.name, checks: project.checks.join('\n'), setup: project.setup.join('\n'), links: project.links.join('\n') }
  })
  const lines = (s) => s.split('\n')
  async function save(e) {
    e.preventDefault()
    if (await act(`/api/projects/${project.id}`, { name: form.name, checks: lines(form.checks), setup: lines(form.setup), links: lines(form.links) })) store.toast('Đã lưu.', false)
  }
  async function remove() {
    if (await act(`/api/projects/${project.id}`, { archived: true })) {
      store.view.project = store.projects.find((p) => p.id !== project.id)?.id ?? ''
      store.view.page = 'work'
      store.pickMission()
    }
  }
  const STATUS = { ok: ['Sẵn sàng', 'var(--ok)'], limited: ['Hết hạn mức', 'var(--you)'], login: ['Cần đăng nhập', 'var(--bad)'], disabled: ['Đang tắt', 'var(--dim)'], missing: ['Chưa cài', 'var(--dim)'] }
  const FROM = { builtin: 'có sẵn', library: 'thư viện của bạn', draft: 'mới, leader vừa viết' }
  let notify = $state(window.Notification?.permission ?? 'denied')
</script>

<div class="page">
  {#if page === 'roles'}
    <div class="split">
      <nav>
        {#each store.roles as r (r.name)}
          <button class:on={r.name === chosen?.name} onclick={() => (role = r.name)}>
            <Icon name={r.name} /><span class="cut"><b>{r.title}</b><small>{FROM[r.status]}{r.version > 1 ? `, bản ${r.version}` : ''}</small></span>
          </button>
        {/each}
        {#each store.meta.role_errors ?? [] as e}<p class="bad">{e}</p>{/each}
      </nav>
      {#if chosen}
        <article>
          <h1>{chosen.title}</h1>
          <p class="soft">{chosen.description}</p>
          <dl>
            <dt>Quyền</dt><dd>{ACCESS[chosen.access]}{chosen.gate ? ', có quyền trả bài' : ''}</dd>
            <dt>CLI</dt><dd>{chosen.harnesses.map((h) => harness(h).name).join(' → ') || 'CLI nào cũng được'}</dd>
            {#if Object.keys(chosen.models).length}<dt>Model</dt><dd>{Object.entries(chosen.models).map(([k, v]) => `${harness(k).name}: ${v}`).join(', ')}</dd>{/if}
            <dt>Skill</dt><dd>{chosen.skills.join(', ') || 'không'}</dd>
            <dt>MCP</dt><dd>{chosen.mcps.join(', ') || 'không'}</dd>
            {#if chosen.paths.length}<dt>Chỉ sửa trong</dt><dd><code>{chosen.paths.join(', ')}</code></dd>{/if}
          </dl>
          <Md text={chosen.body} />
          <p class="dim">Muốn chỉnh, đặt một tệp cùng tên trong <code>{store.meta.config_dir}/roles/</code>.</p>
        </article>
      {/if}
    </div>
  {:else if page === 'context'}
    <article class="wide">
      <h1>Ngữ cảnh</h1>
      <h2>Quy tắc chung cho mọi dự án</h2>
      <textarea class="field" rows="4" bind:value={app} placeholder="Ví dụ: Luôn viết test trước khi sửa lỗi."></textarea>
      <button class="btn" disabled={app === (store.meta.app_context ?? '')} onclick={async () => (await act('/api/app-context', { text: app })) && store.toast('Đã lưu.', false)}>Lưu</button>
      {#if project}
        <h2>{project.name}</h2>
        {#if notes === null}<p class="dim">Đang tải…</p>
        {:else if !notes.length}<p class="soft">Chưa có ghi chú nào. Sau mỗi nhiệm vụ, điều các agent học được sẽ được kiểm chứng rồi ghi vào <code>.rolica/context/</code> trong repo.</p>{/if}
        {#each notes ?? [] as n (n.file)}
          <section class="note">
            <button onclick={() => (note = note === n.file ? '' : n.file)}><b>{n.title}</b><code class="dim">{n.file}</code>{#if n.stale.length}<span class="old">có thể đã cũ</span>{/if}</button>
            {#if note === n.file}
              {#if n.stale.length}<p class="soft">Đã đổi từ lần kiểm chứng trước: <code>{n.stale.join(', ')}</code></p>{/if}
              <Md text={n.body} />
            {/if}
          </section>
        {/each}
      {/if}
    </article>
  {:else if page === 'project' && project}
    <article class="wide">
      <h1>{project.name}</h1>
      <p class="dim"><code>{project.path}</code>, nhánh <code>{project.base_branch}</code></p>
      <form onsubmit={save}>
        <label>Tên<input class="field" bind:value={form.name} /></label>
        <label>Lệnh kiểm tra<small>Mỗi dòng một lệnh. Phải chạy qua thì code mới được gộp.</small><textarea class="field mono" rows="3" bind:value={form.checks}></textarea></label>
        <label>Lệnh chuẩn bị<small>Chạy một lần trong mỗi bản làm việc mới, ví dụ <code>npm ci</code>.</small><textarea class="field mono" rows="2" bind:value={form.setup}></textarea></label>
        <label>Thư mục dùng chung<small>Thư mục ngoài Git mà agent được đọc, ví dụ <code>node_modules</code>.</small><textarea class="field mono" rows="2" bind:value={form.links}></textarea></label>
        <div class="acts"><button class="btn main">Lưu</button><button type="button" class="btn quiet danger" onclick={remove}>Gỡ khỏi Rolica</button></div>
      </form>
    </article>
  {:else}
    <article class="wide">
      <h1>Hệ thống</h1>
      {#if !store.meta.sandboxed}<p class="bad">Kernel không có Landlock nên không thể giới hạn agent.</p>{/if}
      <h2>CLI</h2>
      {#each Object.values(store.harness).sort((a, b) => b.installed - a.installed) as h (h.name)}
        <section class="cli" class:off={!h.installed}>
          <span class="mark" style:--c={harness(h.name).color}>{harness(h.name).mark}</span>
          <div class="cut">
            <b>{harness(h.name).name}</b> <span class="dim num">{h.version}</span>
            <small class="cut"><span style:color={STATUS[h.status]?.[1]}>{STATUS[h.status]?.[0] ?? h.status}</span>{h.until && ['limited', 'login'].includes(h.status) ? `, thử lại lúc ${clock(h.until)}` : ''}{h.installed ? ` · tối đa: ${ACCESS[h.max_access].toLowerCase()}` : ''}</small>
            {#if h.status === 'missing' && h.install}<small>Cài bằng <code>{h.install}</code>, rồi đăng nhập bằng <code>rolica login {h.name}</code>.</small>{/if}
            {#if h.status === 'login'}<small>Chạy <code>{h.login}</code> trong terminal, rồi bấm thử lại.</small>{/if}
          </div>
          <div class="win">
            {#each h.windows as w}
              <span class="num"><small>{WINDOWS[w.name] ?? w.name}</small><i><em style:transform="scaleX({Math.min(1, w.used_percent / 100)})"></em></i>{Math.round(w.used_percent)}%</span>
            {/each}
          </div>
          {#if ['limited', 'login', 'missing'].includes(h.status)}<button class="btn" onclick={() => act(`/api/harness/${h.name}/retry`)}>Thử lại</button>{/if}
        </section>
      {/each}
      <h2>Thông báo</h2>
      {#if notify === 'granted'}<p class="soft">Rolica sẽ báo khi có kế hoạch, câu hỏi hoặc bản review chờ bạn.</p>
      {:else}<button class="btn" onclick={async () => (notify = await Notification.requestPermission())}>Bật thông báo khi cần bạn</button>{/if}
      <h2>Cho Claude Code của bạn làm leader</h2>
      <p class="soft">Chạy lệnh này một lần, rồi trong Claude Code nói “dẫn dắt dự án này bằng Rolica”.</p>
      <pre class="cmd">claude mcp add --scope user rolica -- rolica mcp</pre>
      <p class="dim">Rolica {store.meta.version} · cấu hình tại <code>{store.meta.config_dir}</code></p>
    </article>
  {/if}
</div>

<style>
  .page { height: 100%; overflow-y: auto; }
  .split { display: grid; grid-template-columns: 250px 1fr; height: 100%; }
  nav { border-right: 1px solid var(--line); padding: 14px 10px; overflow-y: auto; }
  nav button { display: flex; gap: 11px; align-items: center; width: 100%; padding: 7px 10px; border-radius: 8px; color: var(--soft); }
  nav button:hover { background: var(--raise); }
  nav button.on { background: var(--lift); color: var(--text); }
  nav b { display: block; font-weight: 600; line-height: 1.3; }
  small { color: var(--dim); font-size: 11.5px; }
  article { padding: 24px 32px 60px; overflow-y: auto; max-width: 820px; overflow-wrap: anywhere; }
  .wide { margin: 0 auto; }
  h1 { font-size: 22px; font-weight: 680; letter-spacing: -0.01em; margin-bottom: 6px; }
  h2 { font-weight: 650; font-size: 15px; margin: 30px 0 9px; }
  dl { display: grid; grid-template-columns: 110px 1fr; gap: 5px 12px; margin: 16px 0 20px; padding: 13px 0; border-block: 1px solid var(--line); }
  dt { color: var(--dim); }
  dd { margin: 0; }
  .btn { margin-top: 8px; }
  .bad { color: var(--bad); }
  .note { border-top: 1px solid var(--line); padding: 9px 0; }
  .note button { display: flex; gap: 11px; align-items: baseline; width: 100%; }
  .old { color: var(--you); font-size: 12px; }
  .note :global(.md) { padding-top: 9px; }
  form { display: grid; gap: 18px; margin-top: 22px; }
  label { display: grid; gap: 4px; font-weight: 600; }
  label small { font-weight: 400; }
  label .field { font-weight: 400; margin-top: 2px; }
  .acts { display: flex; gap: 8px; }
  .cli { display: flex; align-items: center; gap: 14px; padding: 11px 0; border-top: 1px solid var(--line); }
  .cli > div:first-of-type { flex: 1; }
  .cli b { font-weight: 600; }
  .cli small { display: block; }
  .cli .btn { margin: 0; }
  .off { opacity: 0.5; }
  .mark { width: 30px; height: 30px; border-radius: 8px; display: grid; place-items: center; font-weight: 700; color: var(--c); background: color-mix(in srgb, var(--c) 15%, transparent); }
  .win { display: grid; gap: 2px; font-size: 11.5px; color: var(--soft); }
  .win span { display: grid; grid-template-columns: 42px 90px 34px; gap: 8px; align-items: center; text-align: right; }
  .win i { height: 5px; border-radius: 3px; background: var(--lift); overflow: hidden; }
  .win em { display: block; height: 100%; background: var(--soft); transform-origin: left; transition: transform 0.8s var(--ease); }
  .cmd { background: var(--panel); border: 1px solid var(--line); border-radius: 8px; padding: 10px 13px; user-select: all; overflow-x: auto; margin: 8px 0 24px; }
</style>
