<script>
  import { tick } from 'svelte'
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  import Md from './Md.svelte'
  import Offer from './Offer.svelte'
  import Plan from './Plan.svelte'
  import { clock, harness } from './lib.js'
  import { act, store } from './store.svelte.js'

  let { narrow = false } = $props()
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
  let revising = $derived(store.view.revise)

  $effect(() => {
    store.view.project
    shown = 60
    stick = true
    store.view.revise = ''
  })
  $effect(() => {
    if (revising) input.focus()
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
    store.view.revise = ''
    stick = true
    bottom()
    const ok = m ? await act('mission.reject', { id: m, text, version: +ver }) : await act('chat.send', { project: project.id, text })
    if (!ok && !draft) {
      draft = text
      store.view.revise = about
    }
    await tick()
  }
  function key(e) {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault()
      send()
    }
  }
  const answer = (q, text) => text.trim() && act('question.answer', { id: q.id, text })
</script>

<section class="chat" class:narrow aria-label="Trò chuyện với trưởng nhóm">
  <header>
    <Avatar role="leader" size={38} busy={!!run} cli={run?.harness ?? ''} />
    <span class="who">
      <b>Trưởng nhóm</b>
      <small class="cut">
        {#if external}đang do một phiên bên ngoài dẫn dắt
        {:else if run}{run.activity || 'đang suy nghĩ'}
        {:else}{project?.leader_note ? 'đang chờ để làm tiếp' : 'sẵn sàng nghe bạn'}{/if}
      </small>
    </span>
    {#if run}<button class="btn small" onclick={() => act('chat.stop', { project: project.id })} title="Dừng câu trả lời này"><Icon name="stop" size={15} />Dừng</button>{/if}
    {#if external}<button class="btn small" onclick={() => act('chat.release', { project: project.id })}>Lấy lại</button>{/if}
  </header>

  <div class="pane" bind:this={pane} onscroll={scrolled}><div class="log" {@attach follow}>
    {#if all.length > shown}<button class="btn small quiet mid" onclick={() => (shown += 100)}>Tin cũ hơn</button>{/if}
    {#if !all.length && project}
      <div class="hello">
        <p>{project.kind === 'desk' ? 'Cứ nói việc bạn cần, việc gì cũng được.' : `Đây là dự án ${project.name}.`} Trưởng nhóm sẽ tìm hiểu, chọn người phù hợp, rồi đưa kế hoạch để bạn duyệt trước khi làm.</p>
      </div>
    {/if}
    {#each messages as m (m.id)}
      {#if m.kind === 'plan'}
        <Plan mission={store.mission[m.data.mission]} version={m.data.version} title={m.text} />
      {:else if m.kind === 'review'}
        {@const mi = store.mission[m.data.mission]}
        {@const on = mi?.status === 'in_review' && !mi.changes_requested}
        <article class="card" class:open={on}>
          <div class="head"><small>{on ? 'Đã làm xong, mời bạn xem' : 'Kết quả'}</small><b>{mi?.title ?? ''}</b></div>
          <Md text={m.text} />
          {#if mi}<button class="btn {on ? 'main' : ''}" onclick={() => (store.view.review = mi.id)}><Icon name="eye" size={18} />{on ? 'Xem kết quả' : 'Xem lại'}</button>{/if}
        </article>
      {:else if m.kind === 'question'}
        {@const q = store.question[m.data.question]}
        {#if q}
          <article class="card" class:open={q.answer == null}>
            <div class="head"><small>Trưởng nhóm hỏi bạn</small></div>
            <Md text={q.question} />
            {#if q.answer == null}
              {#if q.options.length}<div class="opts">{#each q.options as o}<button class="btn" onclick={() => answer(q, o)}>{o}</button>{/each}</div>{/if}
              <form class="row" onsubmit={(e) => { e.preventDefault(); answer(q, e.target.a.value) }}>
                <input class="field" name="a" placeholder={q.options.length ? 'Hoặc tự viết câu trả lời' : 'Câu trả lời của bạn'} autocomplete="off" aria-label="Câu trả lời" /><button class="btn main">Gửi</button>
              </form>
            {:else}<p class="dim">{q.answer.startsWith('(không cần nữa') ? q.answer.slice(1, -1) : `Bạn trả lời: ${q.answer}`}</p>{/if}
          </article>
        {/if}
      {:else if m.from === 'system'}<p class="note">{m.text}</p>
      {:else}
        <article class={m.from}><Md text={m.text} /><time>{clock(m.at)}</time></article>
      {/if}
    {/each}
    {#each proposals as p (p.id)}<Offer proposal={p} />{/each}
    {#if run}
      <article class="leader" aria-live="polite">
        {#if writing}<Md text={writing} />{:else}<span class="think" title={harness(run.harness).name}><i></i><i></i><i></i></span>{/if}
      </article>
    {:else if project?.leader_note && !external}
      <article class="card" role="status">
        <div class="head"><b>Việc này được giữ lại và sẽ tự chạy tiếp</b></div>
        {#if store.lacks}
          <p>{store.lacks === 'login' ? 'Trợ lý AI trên máy cần bạn đăng nhập trước.' : 'Đội chưa có trợ lý AI nào để làm việc.'}</p>
          <button class="btn main" onclick={() => store.welcome()}>{store.lacks === 'login' ? 'Đăng nhập' : 'Cài trợ lý'}</button>
        {:else}
          <p>{project.leader_note}</p>
          <button class="btn small" onclick={() => store.go('accounts')}><Icon name="key" size={16} />Xem tài khoản AI</button>
        {/if}
      </article>
    {/if}
  </div></div>

  <footer>
    {#if revising}<div class="mode">Bạn đang góp ý cho kế hoạch<button class="btn small quiet" onclick={() => (store.view.revise = '')}>Thôi</button></div>{/if}
    <div class="box">
      <textarea bind:this={input} bind:value={draft} onkeydown={key} rows="1" disabled={!project} placeholder={revising ? 'Bạn muốn đổi gì?' : 'Nhắn cho trưởng nhóm'} aria-label="Tin nhắn"></textarea>
      <button class="go" onclick={send} disabled={!draft.trim()} aria-label="Gửi"><Icon name="send" size={20} /></button>
    </div>
  </footer>
</section>

<style>
  .chat { display: flex; flex-direction: column; min-height: 0; height: 100%; }
  .chat.narrow { background: var(--panel); border-left: 1px solid var(--line); }
  header { display: flex; align-items: center; gap: 0.85rem; padding: 0 1rem; height: 4rem; border-bottom: 1px solid var(--line); flex: none; }
  .chat:not(.narrow) header, .chat:not(.narrow) .log, .chat:not(.narrow) footer > * { width: min(48rem, 100%); margin-inline: auto; }
  .chat:not(.narrow) header { border: 0; }
  .who { flex: 1; min-width: 0; line-height: 1.35; }
  b { font-weight: 600; }
  .who small { display: block; color: var(--dim); font-size: 0.86rem; }
  .pane { flex: 1; overflow-y: auto; overscroll-behavior: contain; }
  .log { padding: 1.1rem 1rem; min-height: 100%; display: flex; flex-direction: column; gap: 1rem; }
  .mid { align-self: center; }
  article { animation: rise 0.35s var(--ease) backwards; overflow-wrap: anywhere; min-width: 0; }
  .user { align-self: flex-end; max-width: 86%; background: var(--lift); padding: 0.65rem 1rem; border-radius: 1.1rem 1.1rem 0.3rem 1.1rem; }
  time { display: block; font-size: 0.82rem; color: var(--dim); margin-top: 0.2rem; }
  .user time { text-align: right; }
  .note { font-size: 0.87rem; color: var(--dim); text-align: center; padding: 0 1rem; overflow-wrap: anywhere; }
  .hello { margin: auto; max-width: 30rem; display: grid; justify-items: center; gap: 1.1rem; text-align: center; color: var(--soft); font-size: 1.06rem; }
  .card { padding: 1rem 1.1rem; display: grid; gap: 0.8rem; justify-items: start; }
  .card > :global(.md) { width: 100%; min-width: 0; }
  .narrow .card { background: var(--bg); }
  .card.open { border-color: var(--you); background: var(--you-soft); }
  .head small { display: block; color: var(--dim); font-size: 0.86rem; }
  .open .head small { color: var(--you-text); font-weight: 600; }
  .opts { display: flex; flex-wrap: wrap; gap: 0.5rem; }
  .opts .btn { white-space: normal; text-align: left; }
  form { width: 100%; }
  .think { display: inline-flex; gap: 0.35rem; padding: 0.5rem 0; }
  .think i { width: 0.5rem; height: 0.5rem; border-radius: 50%; background: var(--run); animation: blink 1.2s infinite; }
  .think i:nth-child(2) { animation-delay: 0.16s; }
  .think i:nth-child(3) { animation-delay: 0.32s; }
  @keyframes blink { 0%, 70%, 100% { opacity: 0.25; transform: none; } 35% { opacity: 1; transform: translateY(-0.2rem); } }
  footer { padding: 0.6rem 1rem 1rem; }
  .mode { display: flex; align-items: center; justify-content: space-between; color: var(--you-text); font-weight: 600; font-size: 0.9rem; padding: 0 0.2rem 0.3rem; }
  .box { display: flex; align-items: flex-end; background: var(--panel); border: 1.5px solid var(--line2); border-radius: 1.15rem; padding: 0.3rem; transition: border-color 0.2s; }
  .box:focus-within { border-color: var(--you); }
  textarea { flex: 1; min-width: 0; border: 0; outline: none; background: none; resize: none; padding: 0.6rem 0.8rem; field-sizing: content; max-height: 14rem; line-height: 1.5; }
  textarea::placeholder { color: var(--dim); }
  .go { width: 2.7rem; height: 2.7rem; border-radius: 0.9rem; display: grid; place-items: center; background: var(--you); color: var(--you-ink); flex: none; transition: opacity 0.2s; }
  .go:disabled { opacity: 0.35; }
</style>
