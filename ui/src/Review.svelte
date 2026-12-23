<script>
  import { untrack } from 'svelte'
  import Diff from './Diff.svelte'
  import Icon from './Icon.svelte'
  import Md from './Md.svelte'
  import { TASK, missionState, parseDiff, span } from './lib.js'
  import { act, get, post, store } from './store.svelte.js'

  let mission = $derived(store.mission[store.view.review])
  let project = $derived(store.project[mission?.project])
  let tasks = $derived(mission ? store.tasks(mission.id) : [])
  let files = $state.raw(null)
  let commit = $state('')
  let comments = $state([])
  let text = $state('')
  let sure = $state(false)
  let busy = $state(false)
  let shut = $state({})
  let active = $derived(mission?.status === 'in_review' && !mission.changes_requested)
  let stale = $derived(active && commit && commit !== mission.review_commit)

  let asked = 0
  let cut = $state(false)
  async function load() {
    const id = mission.id
    const turn = ++asked
    try {
      const r = await get(`/api/missions/${id}/diff`)
      if (turn !== asked || id !== store.view.review) return
      if (commit && commit !== r.commit && comments.length) {
        // Line numbers belong to the old version; keep the words.
        text = [text.trim(), ...comments.map((c) => `${c.file}:${c.line} ${c.text}`)].filter(Boolean).join('; ')
        comments = []
      }
      cut = r.cut
      // Code first; what the team noted for itself comes last.
      const notes = (f) => f.path.startsWith('.rolica/')
      files = parseDiff(r.diff).sort((a, b) => notes(a) - notes(b))
      commit = r.commit
      sure = false
    } catch (e) {
      files = []
      store.toast(e.message)
    }
  }
  // Only opening a review loads it. When the leader changes something meanwhile,
  // the user is told and decides when to see the new version.
  $effect(() => {
    if (store.view.review) untrack(load)
  })
  const focus = (n) => {
    const back = document.activeElement
    n.focus()
    return () => back?.focus?.()
  }
  function key(e) {
    if (e.key !== 'Escape') return
    if (e.target.closest('input,textarea')) e.target.blur()
    else store.view.review = ''
  }

  async function changes() {
    busy = true
    if (await act(`/api/missions/${mission.id}/changes`, { text, comments })) store.view.review = ''
    busy = false
  }
  async function merge() {
    if (!sure) return (sure = true)
    busy = true
    try {
      const r = await post(`/api/missions/${mission.id}/merge`, { commit })
      if (r.result === 'resync') store.toast(`${project.base_branch} vừa có commit mới. Rolica đang gộp và kiểm tra lại, bạn sẽ được duyệt lần nữa.`, false)
      else store.toast(`Đã merge vào ${project.base_branch}.`, false)
      store.view.review = ''
    } catch (e) {
      store.toast(e.message)
    }
    busy = false
    sure = false
  }
  /** Files that tools run by themselves deserve a second look before a merge. */
  const RUNS = /^(\.github\/|\.gitlab-ci|\.claude\/|\.mcp\.json|\.husky\/|\.vscode\/|\.envrc|\.gitattributes|\.gitmodules)|(^|\/)(package\.json|build\.rs|Makefile|setup\.py|conftest\.py)$/
  const jump = (p) => document.getElementById(`f:${p}`)?.scrollIntoView({ behavior: 'smooth', block: 'start' })
  const MARK = { A: ['thêm', 'var(--ok)'], D: ['xoá', 'var(--bad)'], R: ['đổi tên', 'var(--note)'], M: ['sửa', 'var(--dim)'] }
</script>

<svelte:window onkeydown={key} />

{#if mission}
  <div class="review" role="dialog" aria-modal="true" aria-label="Review" tabindex="-1" {@attach focus}>
    <header>
      <div class="cut"><b class="cut">{mission.title}</b><small style:color={missionState(mission).color}>{missionState(mission).text}</small></div>
      <button class="btn quiet" onclick={() => (store.view.review = '')}><Icon name="close" />Đóng</button>
    </header>
    <div class="body">
      <nav>
        <Md text={mission.summary} />
        {#if mission.how_to_test}<h3>Cách thử</h3><Md text={mission.how_to_test} />{/if}
        <h3>Kiểm tra của dự án</h3>
        {#if !mission.checks.length}<p class="dim">Dự án chưa cấu hình lệnh kiểm tra.</p>{/if}
        {#each mission.checks as c}
          <details class="check"><summary><i style:background={c.ok ? 'var(--ok)' : 'var(--bad)'}></i><code class="cut">{c.command}</code><span class="dim num">{c.new?.length ? 'hỏng từ trước, có lỗi mới · ' : c.unclear ? 'hỏng từ trước, không so được · ' : !c.ok && mission.broken_before?.includes(c.command) ? 'hỏng từ trước · ' : ''}{c.seconds < 10 ? `${c.seconds.toFixed(1).replace('.', ',')}s` : span(c.seconds * 1000)}</span></summary><pre>{c.output || '(không in gì)'}</pre></details>
        {/each}
        <h3>Đội đã làm</h3>
        {#each tasks as t (t.id)}
          <details class="check">
            <summary><i style:background={TASK[t.status].color}></i><span class="cut">{t.title}</span><span class="dim">{t.gate && t.status === 'done' ? 'đạt' : t.status === 'cancelled' ? 'bỏ' : ''}</span></summary>
            {#if t.status === 'cancelled'}<p class="soft">{t.waiting}</p>{:else if t.report}<Md text={t.report.summary} />{/if}
          </details>
        {/each}
        {#if files?.length}
          <h3>{files.length} tệp</h3>
          {#each files as f}
            <button class="f" onclick={() => jump(f.path)}><span class="cut">{f.path}</span><small style:color={MARK[f.status][1]}>{MARK[f.status][0]}</small></button>
          {/each}
        {/if}
      </nav>
      <main>
        {#if cut}<p class="warn">Thay đổi quá lớn nên chỉ hiện phần đầu. Xem đủ bằng: <code>git diff {project.base_branch}...{mission.branch}</code></p>{/if}
        {#if files === null}<p class="dim">Đang tải thay đổi…</p>{:else if !files.length}<p class="dim">Không có thay đổi nào.</p>{/if}
        {#each files ?? [] as f (f.path)}
          <section id="f:{f.path}">
            <button class="fh" onclick={() => (shut[f.path] = !shut[f.path])}>
              <span class="turn" class:shut={shut[f.path]}><Icon name="chevron" size={13} /></span><code class="cut">{f.path}</code>
              {#if RUNS.test(f.path)}<small class="auto" title="Công cụ có thể tự chạy tệp này. Hãy đọc kỹ.">có thể tự chạy</small>{/if}
              <span class="num"><b class="a">+{f.add}</b> <b class="d">−{f.del}</b></span>
            </button>
            {#if !shut[f.path]}
              <Diff file={f} {comments} onadd={active ? (c) => comments.push(c) : null} onremove={(c) => (comments = comments.filter((x) => x !== c))} />
            {/if}
          </section>
        {/each}
      </main>
    </div>
    {#if active}
      <footer>
        {#if mission.note}<p class="warn"><Icon name="warn" size={15} />{mission.note}</p>{/if}
        {#if stale}
          <p class="warn">Leader vừa cập nhật nhiệm vụ này.</p><span class="grow"></span><button class="btn main" onclick={load}>Tải bản mới</button>
        {:else}
          <input class="field" bind:value={text} placeholder="Góp ý chung cho leader" aria-label="Góp ý chung" />
          <button class="btn" disabled={busy || (!text.trim() && !comments.length)} onclick={changes}>Yêu cầu sửa{comments.length ? ` (${comments.length})` : ''}</button>
          <button class="btn main" disabled={busy || files === null} onclick={merge} onblur={() => (sure = false)}><Icon name="merge" size={15} />{busy ? 'Đang xử lý' : sure ? `Bấm lần nữa để merge vào ${project.base_branch}` : `Merge vào ${project.base_branch}`}</button>
        {/if}
      </footer>
    {/if}
  </div>
{/if}

<style>
  .review { position: fixed; inset: 0; z-index: 20; background: var(--bg); display: flex; flex-direction: column; animation: open 0.3s var(--ease); }
  @keyframes open { from { opacity: 0; transform: translateY(14px); } }
  header { height: 56px; display: flex; align-items: center; gap: 16px; padding: 0 10px 0 22px; border-bottom: 1px solid var(--line); background: var(--panel); flex: none; }
  header div { flex: 1; line-height: 1.35; }
  header b { display: block; font-weight: 650; font-size: 15px; }
  .body { flex: 1; min-height: 0; display: grid; grid-template-columns: 360px 1fr; }
  nav { overflow-y: auto; padding: 18px 22px; border-right: 1px solid var(--line); background: var(--panel); overflow-wrap: anywhere; }
  h3 { font-weight: 650; margin: 20px 0 6px; }
  main { overflow-y: auto; padding: 18px 22px; }
  section { border: 1px solid var(--line); border-radius: 10px; margin-bottom: 14px; background: var(--panel); overflow: clip; scroll-margin-top: 10px; }
  .fh { position: sticky; top: -18px; z-index: 1; display: flex; gap: 9px; align-items: center; width: 100%; padding: 8px 14px; background: var(--raise); }
  .fh .cut { flex: 1; }
  .turn { transform: rotate(90deg); transition: transform 0.2s; color: var(--dim); }
  .turn.shut { transform: none; }
  .auto { color: var(--you); }
  .a { color: var(--ok); font-weight: 500; }
  .d { color: var(--bad); font-weight: 500; }
  .check summary { list-style: none; display: flex; gap: 9px; align-items: center; cursor: pointer; padding: 3px 0; }
  .check summary .cut { flex: 1; }
  .check i { width: 7px; height: 7px; border-radius: 50%; flex: none; }
  .check[open] { padding-bottom: 8px; }
  .check pre { white-space: pre-wrap; max-height: 280px; overflow: auto; background: var(--bg); padding: 9px 11px; border-radius: 8px; font-size: 11.5px; margin: 4px 0; }
  .f { display: flex; gap: 10px; width: 100%; padding: 2px 0; font: 12px var(--mono); line-height: 1.7; color: var(--soft); direction: ltr; }
  .f .cut { flex: 1; }
  .f small { font-family: var(--sans); }
  .f:hover { color: var(--text); }
  footer { display: flex; align-items: center; flex-wrap: wrap; gap: 10px; padding: 12px 22px; border-top: 1px solid var(--line2); background: var(--panel); }
  footer .field { flex: 1; min-width: 220px; }
  .warn { display: flex; gap: 8px; align-items: center; color: var(--you); }
  footer .warn:first-child:not(:only-child) { flex-basis: 100%; }
  .grow { flex: 1; }
</style>
