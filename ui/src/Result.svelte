<script>
  import { untrack } from 'svelte'
  import Diff from './Diff.svelte'
  import Icon from './Icon.svelte'
  import Md from './Md.svelte'
  import Preview from './Preview.svelte'
  import Sure from './Sure.svelte'
  import { TASK, fileKind, missionState, parseDiff, span } from './lib.js'
  import { act, get, store } from './store.svelte.js'

  let { mission, onclose } = $props()
  let project = $derived(store.project[mission.project])
  let tasks = $derived(store.tasks(mission.id))
  let files = $state.raw(null)
  let bases = $state.raw({})
  let version = $state('')
  let cut = $state(false)
  let picked = $state('')
  let how = $state('view')
  let comments = $state([])
  let text = $state('')
  let asking = $state(false)
  let busy = $state(false)
  let active = $derived(mission.status === 'in_review' && !mission.changes_requested)
  let stale = $derived(active && version && version !== mission.review)
  let file = $derived(files?.find((f) => f.id === picked))
  let several = $derived(new Set((files ?? []).map((f) => f.project)).size > 1)
  let taken = $derived(mission.status === 'merged' && !mission.undone)
  let place = $derived(project?.kind === 'desk' ? 'thư mục Việc chung' : `dự án ${project?.name}`)

  let turn = 0
  async function load() {
    const id = mission.id
    const me = ++turn
    try {
      const r = await get('mission.diff', { id })
      const at = {}
      for (const p of r.parts) at[p.project] = new URL((await get('mission.preview', { id, project: p.project })).url).pathname
      if (me !== turn) return
      if (version && version !== r.version && comments.length) {
        // Line numbers belong to the old version; keep the words.
        text = [text.trim(), ...comments.map((c) => `${c.file}:${c.line} ${c.text}`)].filter(Boolean).join('; ')
        comments = []
      }
      // What the team noted for itself comes last.
      const notes = (f) => f.path.startsWith('.rolica/')
      files = r.parts.flatMap((p) => parseDiff(p.diff).map((f) => ({ ...f, id: `${p.project}:${f.path}`, project: p.project, home: p.name, git: p.kind === 'git' }))).sort((a, b) => notes(a) - notes(b))
      bases = at
      cut = r.parts.some((p) => p.cut)
      version = r.version
      if (!files.some((f) => f.id === picked)) pick(files.find((f) => f.status !== 'D' && ['doc', 'web', 'image', 'pdf'].includes(fileKind(f.path)) && !f.path.startsWith('.')) ?? files.find((f) => f.status !== 'D') ?? files[0])
    } catch (e) {
      files = []
      store.toast(e.message)
    }
  }
  // Only opening a result loads it. When the team changes something meanwhile,
  // the user is told and decides when to see the new version.
  $effect(() => {
    if (mission.id) untrack(load)
  })
  function pick(f) {
    if (!f) return
    picked = f.id
    // Code is judged by its changes, everything else by how it looks.
    how = f.status === 'D' || (f.git && ['code', 'text'].includes(fileKind(f.path))) ? 'diff' : 'view'
  }
  const address = (f) => bases[f.project] + f.path.split('/').map(encodeURIComponent).join('/')
  const name = (p) => p.split('/').at(-1)
  const folder = (p) => p.split('/').slice(0, -1).join(' / ')

  async function changes() {
    busy = true
    if (await act('mission.changes', { id: mission.id, text, comments })) onclose()
    busy = false
  }
  async function accept() {
    busy = true
    const r = await act('mission.accept', { id: mission.id, version })
    if (r?.result === 'resync') store.toast('Dự án vừa có thay đổi mới. Đội đang ghép và kiểm tra lại, bạn sẽ được xem lần nữa.', false)
    else if (r) store.toast(`Đã đưa kết quả vào ${place}.`, false)
    if (r?.result === 'resync') onclose()
    busy = false
  }
  async function undo() {
    if (await act('mission.undo', { id: mission.id })) store.toast('Đã hoàn tác. Mọi thứ trở lại như trước.', false)
  }
  const show = (n) => {
    n.showModal()
    return () => n.close()
  }
  const focus = (n) => n.focus()
  /** Files that tools run by themselves deserve a second look. */
  const RUNS = /^(\.github\/|\.gitlab-ci|\.claude\/|\.mcp\.json|\.husky\/|\.vscode\/|\.envrc|\.gitattributes|\.gitmodules)|(^|\/)(package\.json|build\.rs|Makefile|setup\.py|conftest\.py)$/
  const MARK = { A: ['mới', 'var(--ok)'], D: ['đã xoá', 'var(--bad)'], R: ['đổi tên', 'var(--note)'], M: ['đã sửa', 'var(--dim)'] }
  const old = (c) => mission.parts.some((p) => p.project === c.project && p.broken_before.includes(c.command))
</script>

<dialog {@attach show} aria-label="Kết quả" oncancel={(e) => (e.preventDefault(), onclose())}>
  <header>
    <div class="grow"><h1 class="cut">{mission.title}</h1><p style:color={missionState(mission).color}>{missionState(mission).text}</p></div>
    <button class="btn quiet" onclick={onclose}><Icon name="close" size={18} />Đóng</button>
  </header>
  <div class="body">
    <nav>
      <Md text={mission.summary || mission.goal} />
      {#if mission.how_to_test}<h2>Cách xem thử</h2><Md text={mission.how_to_test} />{/if}
      <h2>{files?.length ? `${files.length} tệp` : 'Tệp'}</h2>
      {#if files && !files.length}<p class="dim">Việc này không tạo hay sửa tệp nào.</p>{/if}
      {#each files ?? [] as f, i (f.id)}
        {#if several && f.project !== files[i - 1]?.project}<h3>{f.home}</h3>{/if}
        <button class="f" class:on={f.id === picked} onclick={() => pick(f)} title={f.path}>
          <Icon name={fileKind(f.path) === 'image' ? 'image' : 'file'} size={19} />
          <span class="grow"><b class="cut">{name(f.path)}</b>{#if folder(f.path)}<small class="cut">{folder(f.path)}</small>{/if}</span>
          <small style:color={MARK[f.status][1]}>{MARK[f.status][0]}</small>
        </button>
      {/each}
      {#if mission.checks.length}
        <h2>Kiểm tra tự động</h2>
        {#each mission.checks as c}
          <details><summary><i style:background={c.ok ? 'var(--ok)' : 'var(--bad)'}></i><code class="cut grow">{c.command}</code><small>{c.new?.length ? 'có lỗi mới' : c.ok ? span(c.seconds * 1000) : old(c) ? 'hỏng từ trước' : 'không đạt'}</small></summary><pre>{c.output || '(không có gì)'}</pre></details>
        {/each}
      {/if}
      <h2>Đội đã làm</h2>
      {#each tasks as t (t.id)}
        <details><summary><i style:background={TASK[t.status].color}></i><span class="cut grow">{t.title}</span><small>{t.gate && t.status === 'done' ? 'đạt' : t.status === 'cancelled' ? 'bỏ' : ''}</small></summary>
          {#if t.status === 'cancelled'}<p class="soft">{t.waiting}</p>{:else if t.report}<Md text={t.report.summary} />{/if}</details>
      {/each}
    </nav>
    <main>
      {#if cut}<p class="warn"><Icon name="warn" size={18} />Có quá nhiều thay đổi nên chỉ hiện phần đầu.</p>{/if}
      {#if files === null}<p class="dim pad">Đang mở kết quả…</p>
      {:else if file}
        <div class="fh">
          <div class="grow"><b class="cut">{name(file.path)}</b>{#if RUNS.test(file.path)}<small class="auto">Máy có thể tự chạy tệp này, hãy xem kỹ</small>{/if}</div>
          {#if file.status !== 'D'}
            <div class="how" role="group">{#each [['view', 'Xem'], ['diff', 'Thay đổi']] as [k, n]}<button class:on={how === k} aria-pressed={how === k} onclick={() => (how = k)}>{n}</button>{/each}</div>
            <a class="btn small quiet" href="{address(file)}?save" download title="Lưu một bản về máy"><Icon name="save" size={17} />Lưu</a>
          {/if}
        </div>
        <div class="see">
          {#key file.id + how}
            {#if how === 'view' && file.status !== 'D'}<Preview path={file.path} url={address(file)} />
            {:else}<Diff {file} {comments} onadd={active ? (c) => comments.push(c) : null} onremove={(c) => (comments = comments.filter((x) => x !== c))} />{/if}
          {/key}
        </div>
      {/if}
    </main>
  </div>
  {#if active || taken || mission.undone}
    <footer>
      {#if active && mission.note}<p class="warn"><Icon name="warn" size={18} />{mission.note}</p>{/if}
      {#if stale}<p class="grow">Đội vừa sửa xong một bản mới hơn.</p><button class="btn main big" onclick={load}>Xem bản mới</button>
      {:else if active}
        {#if asking || comments.length}
          <input class="field grow" bind:value={text} {@attach focus} placeholder="Bạn muốn sửa gì? Viết bằng lời của bạn" onkeydown={(e) => e.key === 'Enter' && !e.isComposing && text.trim() && changes()} />
          <button class="btn quiet" onclick={() => ((asking = false), (comments = []))}>Thôi</button>
          <button class="btn main big" disabled={busy || (!text.trim() && !comments.length)} onclick={changes}>Gửi yêu cầu sửa{comments.length ? ` (${comments.length} góp ý)` : ''}</button>
        {:else}
          <p class="grow soft">Kết quả sẽ được đưa vào <b>{place}</b>. Nhận rồi vẫn hoàn tác được.</p>
          <button class="btn big" onclick={() => (asking = true)}>Nhờ sửa lại</button>
          <button class="btn main big" disabled={busy || files === null} onclick={accept}><Icon name="check" size={20} />{busy ? 'Đang đưa vào…' : 'Nhận kết quả'}</button>
        {/if}
      {:else if taken}
        <p class="grow got"><Icon name="check" size={20} />Kết quả đã nằm trong {place}.</p>
        <Sure cls="btn quiet" ask="Bấm lần nữa để hoàn tác" onsure={undo}><Icon name="undo" size={18} />Hoàn tác</Sure>
        <button class="btn main big" onclick={() => act('project.open', { project: file?.project ?? mission.project, path: file && file.status !== 'D' ? file.path.split('/').slice(0, -1).join('/') : '' })}><Icon name="folder" size={19} />Mở thư mục</button>
      {:else}<p class="grow soft">Bạn đã hoàn tác kết quả này. Các tệp ở đây chỉ còn để xem lại.</p>{/if}
    </footer>
  {/if}
</dialog>

<style>
  dialog { width: min(96vw, 100rem); height: min(95vh, 76rem); max-width: none; max-height: none; flex-direction: column; overflow: hidden; }
  dialog[open] { display: flex; }
  header { display: flex; align-items: center; gap: 1rem; padding: 0.8rem 0.8rem 0.8rem 1.6rem; border-bottom: 1px solid var(--line); flex: none; }
  h1 { font-weight: 700; font-size: 1.25rem; letter-spacing: -0.01em; }
  header p { font-size: 0.92rem; font-weight: 500; }
  .body { flex: 1; min-height: 0; display: grid; grid-template-columns: 23rem minmax(0, 1fr); }
  nav { overflow-y: auto; padding: 1.2rem 1.6rem; border-right: 1px solid var(--line); overflow-wrap: anywhere; }
  h2 { font-weight: 600; margin: 1.6rem 0 0.4rem; }
  h3 { color: var(--dim); font-size: 0.88rem; margin: 0.6rem 0 0.2rem; }
  b { font-weight: 600; }
  .f { display: flex; align-items: center; gap: 0.75rem; width: calc(100% + 1.4rem); margin: 0 -0.7rem; padding: 0.5rem 0.7rem; border-radius: 0.7rem; color: var(--soft); }
  .f:hover { background: var(--raise); }
  .f.on { background: var(--lift); color: var(--text); }
  .f b { display: block; font-weight: 500; }
  small { display: block; color: var(--dim); font-size: 0.85rem; }
  main { background: var(--bg); display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  .fh { display: flex; align-items: center; gap: 0.7rem; padding: 0.6rem 1.2rem; flex: none; }
  .fh b { display: block; }
  .auto { color: var(--you-text); }
  .how { display: flex; border: 1px solid var(--line2); border-radius: 0.65rem; overflow: hidden; background: var(--panel); }
  .how button { padding: 0.35rem 0.9rem; font-size: 0.92rem; font-weight: 500; color: var(--soft); }
  .how .on { background: var(--lift); color: var(--text); }
  a { text-decoration: none; }
  .see { flex: 1; min-height: 0; overflow: auto; background: var(--panel); border-top: 1px solid var(--line); }
  details summary { list-style: none; display: flex; gap: 0.65rem; align-items: center; cursor: pointer; padding: 0.25rem 0; }
  details i { width: 0.55rem; height: 0.55rem; border-radius: 50%; flex: none; }
  details[open] { padding-bottom: 0.6rem; }
  details pre { white-space: pre-wrap; max-height: 18rem; overflow: auto; background: var(--bg); padding: 0.6rem 0.75rem; border-radius: 0.6rem; font-size: 0.8rem; margin: 0.3rem 0; }
  footer { display: flex; align-items: center; flex-wrap: wrap; gap: 0.7rem; padding: 0.9rem 1.6rem; border-top: 1px solid var(--line2); flex: none; }
  .warn { display: flex; gap: 0.6rem; align-items: center; color: var(--you-text); background: var(--you-soft); padding: 0.5rem 1rem; border-radius: 0.6rem; }
  main .warn { margin: 0.8rem 1.2rem 0; }
  footer .warn { flex-basis: 100%; }
  .got { display: flex; gap: 0.6rem; align-items: center; color: var(--ok); font-weight: 500; }
  .pad { padding: 1.2rem; }
  footer .field { min-width: 14rem; }
  @media (max-width: 860px) { dialog { width: 100vw; height: 100vh; border-radius: 0; border: 0; } .body { display: block; overflow-y: auto; } nav { border-right: 0; overflow: visible; } .see { overflow: visible; } }
  @media (max-width: 560px) { footer { padding: 0.8rem 1.1rem; } footer > p { flex: 1 0 100%; } footer > :global(.btn) { flex: 1; } }
</style>
