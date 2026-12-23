<script>
  import { tick } from 'svelte'
  import Icon from './Icon.svelte'
  import Md from './Md.svelte'
  import { clock, harness } from './lib.js'
  import { act, store } from './store.svelte.js'

  let project = $derived(store.project[store.view.project])
  let all = $derived(Object.values(store.message).filter((m) => m.project === store.view.project))
  let shown = $state(60)
  let messages = $derived(all.slice(-shown))
  let run = $derived(store.leaderRun(store.view.project))
  let writing = $derived(run ? store.live[run.id]?.replace(/\bNOOP\b\s*$/, '') : '')
  let proposals = $derived(Object.values(store.proposal).filter((p) => p.project === store.view.project && p.status === 'open'))
  let external = $derived(project?.leader === 'external')

  let draft = $state('')
  let input = $state()
  let pane = $state()
  let stick = true
  let revising = $state('')

  $effect(() => {
    store.view.project
    shown = 60
    stick = true
    revising = ''
  })
  const bottom = () => stick && pane && (pane.scrollTop = pane.scrollHeight)
  // Fonts, long answers and opened details change the height after the text is in.
  const follow = (n) => {
    const o = new ResizeObserver(bottom)
    o.observe(n)
    return () => o.disconnect()
  }
  const scrolled = () => (stick = pane.scrollHeight - pane.scrollTop - pane.clientHeight < 60)

  async function send() {
    const text = draft.trim()
    if (!text) return
    const about = revising
    const [m, ver] = about.split(':')
    draft = ''
    revising = ''
    stick = true
    bottom()
    const ok = m ? await act(`/api/missions/${m}/reject`, { text, version: +ver }) : await act('/api/chat', { project: project.id, text })
    if (!ok && !draft) {
      draft = text
      revising = about
    }
    await tick()
    grow()
  }
  function key(e) {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault()
      send()
    }
  }
  function grow() {
    if (!input) return
    input.style.height = 'auto'
    input.style.height = `${Math.min(220, input.scrollHeight + 2)}px`
  }
  function revise(m) {
    revising = `${m.id}:${m.plan_version}`
    input.focus()
  }
  const KIND = { promote_role: 'Giữ vai trò mới trong thư viện?', update_role: 'Cập nhật vai trò trong thư viện?', app_context: 'Thêm quy tắc chung cho mọi dự án?' }
</script>

<section class="chat" aria-label="Trò chuyện với leader">
  <header>
    <span class="star" class:busy={run}><Icon name="leader" size={17} /></span>
    <span class="who">
      <b>Leader</b>
      <small class="cut">
        {#if external}phiên bên ngoài đang dẫn dắt
        {:else if run}{harness(run.harness).name} · {run.activity || 'đang nghĩ'}
        {:else}{project?.leader_note || 'sẵn sàng'}{/if}
      </small>
    </span>
    {#if run}<button class="btn quiet" onclick={() => act(`/api/projects/${project.id}/leader/stop`)} title="Dừng lượt này"><Icon name="stop" size={14} /></button>{/if}
    {#if external}<button class="btn quiet" onclick={() => act(`/api/projects/${project.id}/leader/release`)}>Lấy lại</button>{/if}
  </header>

  <div class="pane" bind:this={pane} onscroll={scrolled}><div class="log" {@attach follow}>
    {#if all.length > shown}<button class="btn quiet" onclick={() => (shown += 100)}>Tin cũ hơn</button>{/if}
    {#if !all.length && project}
      <div class="hello">
        <p>Nói cho leader biết bạn cần gì trên <b>{project.name}</b>. Leader sẽ đọc code, lập kế hoạch rồi hỏi bạn duyệt.</p>
      </div>
    {/if}
    {#each messages as m (m.id)}
      {#if m.kind === 'plan'}
        {@const mi = store.mission[m.data.mission]}
        {#if mi}
          {@const open = mi.status === 'awaiting_approval' && mi.plan_version === m.data.version}
          {@const tasks = store.tasks(mi.id)}
          <article class="card" class:open>
            <button class="head" onclick={() => store.openMission(mi.id)}>
              <span class="tag">Kế hoạch{m.data.version > 1 ? ` · bản ${m.data.version}` : ''}</span>
              <b>{m.text}</b>
            </button>
            {#if mi.plan_version !== m.data.version}
              <p class="dim">Đã có bản mới hơn.</p>
            {:else}
              {#if open}
                <ol>
                  {#each tasks as t (t.id)}
                    <li>
                      <button onclick={() => (store.openMission(mi.id), (store.view.task = t.id))}>
                        <span class="ic"><Icon name={t.role} size={14} /></span>
                        <span class="cut">{t.title}</span>
                        <small>{store.role(t.role)?.title ?? t.role}{store.role(t.role)?.status === 'draft' ? ' (mới)' : ''}</small>
                      </button>
                    </li>
                  {/each}
                </ol>
                <div class="acts">
                  <button class="btn main" onclick={() => act(`/api/missions/${mi.id}/approve`, { version: mi.plan_version })}><Icon name="check" size={15} />Duyệt</button>
                  <button class="btn" onclick={() => revise(mi)}>Góp ý</button>
                  <button class="btn quiet" onclick={() => act(`/api/missions/${mi.id}/reject`, { text: '', version: mi.plan_version })}>Bỏ</button>
                </div>
              {:else}
                <p class="dim">{tasks.length} việc · {['rejected'].includes(mi.status) ? 'bạn đã bỏ' : 'bạn đã duyệt'}</p>
              {/if}
            {/if}
          </article>
        {:else}
          <article class="card"><div class="head"><span class="tag">Kế hoạch</span><b>{m.text}</b></div></article>
        {/if}
      {:else if m.kind === 'review'}
        {@const mi = store.mission[m.data.mission]}
        <article class="card" class:open={mi?.status === 'in_review' && !mi.changes_requested}>
          <div class="head"><span class="tag">Sẵn sàng review</span><b>{mi?.title ?? ''}</b></div>
          <Md text={m.text} />
          {#if mi}
            <div class="acts"><button class="btn {mi.status === 'in_review' && !mi.changes_requested ? 'main' : ''}" onclick={() => (store.view.review = mi.id)}>{mi.status === 'merged' ? 'Xem lại' : 'Mở review'}</button></div>
          {/if}
        </article>
      {:else if m.kind === 'question'}
        {@const q = store.question[m.data.question]}
        {#if q}
          <article class="card" class:open={q.answer == null}>
            <div class="head"><span class="tag">Leader hỏi</span></div>
            <Md text={q.question} />
            {#if q.answer == null}
              <div class="acts wrap">
                {#each q.options as o}<button class="btn" onclick={() => act(`/api/questions/${q.id}`, { text: o })}>{o}</button>{/each}
              </div>
              <form onsubmit={(e) => { e.preventDefault(); act(`/api/questions/${q.id}`, { text: e.target.a.value }) }}>
                <input class="field" name="a" placeholder="Câu trả lời của bạn" autocomplete="off" aria-label="Câu trả lời" />
              </form>
            {:else}<p class="dim">{q.answer.startsWith('(không cần nữa') ? q.answer.slice(1, -1) : `Bạn trả lời: ${q.answer}`}</p>{/if}
          </article>
        {/if}
      {:else if m.from === 'system'}
        <p class="note">{m.text}</p>
      {:else}
        <article class={m.from}>
          <Md text={m.text} />
          <time>{clock(m.at)}</time>
        </article>
      {/if}
    {/each}
    {#each proposals as p (p.id)}
      <article class="card open">
        <div class="head"><span class="tag">{KIND[p.kind]}</span><b>{p.title}</b></div>
        <p class="soft">{p.reason}</p>
        {#if p.kind === 'app_context'}<Md text={p.body} />{:else}
          <details><summary>Xem nội dung vai trò</summary><pre>{p.body}</pre></details>
        {/if}
        <div class="acts">
          <button class="btn main" onclick={() => act(`/api/proposals/${p.id}`, { accept: true })}>Đồng ý</button>
          <button class="btn quiet" onclick={() => act(`/api/proposals/${p.id}`, { accept: false })}>Không</button>
        </div>
      </article>
    {/each}
    {#if run}
      <article class="leader">
        {#if writing}<Md text={writing} />{:else}<span class="think"><i></i><i></i><i></i></span>{/if}
      </article>
    {/if}
  </div></div>

  <footer>
    {#if revising}
      <div class="mode">Góp ý cho kế hoạch <button aria-label="Thôi góp ý" onclick={() => (revising = '')}><Icon name="close" size={13} /></button></div>
    {/if}
    <div class="box">
      <textarea bind:this={input} bind:value={draft} oninput={grow} onkeydown={key} rows="1" class="field" disabled={!project} placeholder={revising ? 'Bạn muốn đổi gì trong kế hoạch?' : 'Nhắn cho leader'} aria-label="Tin nhắn"></textarea>
      <button class="go" onclick={send} disabled={!draft.trim()} aria-label="Gửi"><Icon name="send" size={16} /></button>
    </div>
  </footer>
</section>

<style>
  .chat { display: flex; flex-direction: column; min-height: 0; height: 100%; background: var(--panel); }
  header { display: flex; align-items: center; gap: 11px; padding: 0 10px 0 16px; height: 56px; border-bottom: 1px solid var(--line); flex: none; }
  .star { color: var(--you); }
  .star.busy { animation: spin 3s var(--ease) infinite; }
  @keyframes spin { to { transform: rotate(72deg); } }
  .who { flex: 1; min-width: 0; line-height: 1.35; }
  .who b { font-weight: 650; }
  .who small { display: block; color: var(--dim); font-size: 11.5px; }
  .pane { flex: 1; overflow-y: auto; overscroll-behavior: contain; }
  .log { padding: 16px; min-height: 100%; display: flex; flex-direction: column; gap: 13px; }
  article { animation: rise 0.35s var(--ease) backwards; overflow-wrap: anywhere; }
  @keyframes rise { from { opacity: 0; transform: translateY(8px); } }
  .user { align-self: flex-end; max-width: 88%; background: var(--lift); padding: 8px 13px; border-radius: 13px 13px 4px 13px; }
  time { display: block; font-size: 10.5px; color: var(--dim); margin-top: 3px; }
  .user time { text-align: right; }
  .note { font-size: 12px; color: var(--dim); text-align: center; padding: 0 12px; overflow-wrap: anywhere; }
  .hello { margin: auto 6px; color: var(--soft); font-size: 14.5px; }
  .card { border: 1px solid var(--line); border-radius: 12px; padding: 12px 13px; background: var(--bg); display: grid; gap: 9px; min-width: 0; }
  .card.open { border-color: rgb(255 180 84 / 0.5); }
  .head { display: grid; gap: 1px; }
  .head b { font-weight: 650; font-size: 14px; }
  .tag { font-size: 11.5px; color: var(--you); }
  .card:not(.open) .tag { color: var(--dim); }
  ol { list-style: none; margin: 0; padding: 0; display: grid; gap: 1px; }
  li button { width: 100%; display: flex; align-items: center; gap: 8px; padding: 4px 6px; margin: 0 -6px; border-radius: 6px; font-size: 12.5px; }
  li button:hover { background: var(--raise); }
  li .cut { flex: 1; }
  li small { color: var(--dim); white-space: nowrap; }
  .ic { color: var(--dim); }
  .acts { display: flex; gap: 7px; }
  .acts.wrap { flex-wrap: wrap; }
  .acts.wrap .btn { white-space: normal; height: auto; min-height: 32px; padding: 5px 12px; }
  summary { cursor: pointer; color: var(--soft); font-size: 12.5px; }
  details pre { white-space: pre-wrap; max-height: 300px; overflow: auto; font-size: 11.5px; color: var(--soft); }
  .think { display: inline-flex; gap: 5px; padding: 6px 0; }
  .think i { width: 6px; height: 6px; border-radius: 50%; background: var(--dim); animation: blink 1.2s infinite; }
  .think i:nth-child(2) { animation-delay: 0.16s; }
  .think i:nth-child(3) { animation-delay: 0.32s; }
  @keyframes blink { 0%, 70%, 100% { opacity: 0.3; } 35% { opacity: 1; } }
  footer { padding: 10px 14px 14px; border-top: 1px solid var(--line); }
  .mode { display: flex; align-items: center; gap: 8px; color: var(--you); font-size: 12px; padding: 0 2px 6px; }
  .box { position: relative; }
  .box textarea { padding: 10px 46px 10px 13px; min-height: 42px; border-radius: 12px; display: block; }
  .go { position: absolute; right: 6px; bottom: 6px; width: 30px; height: 30px; border-radius: 8px; display: grid; place-items: center; background: var(--you); color: #241703; transition: opacity 0.2s, transform 0.2s var(--ease); }
  .go:disabled { opacity: 0; transform: scale(0.7); }
</style>
