<script>
  import { untrack } from 'svelte'
  import Avatar from './Avatar.svelte'
  import Composer from './Composer.svelte'
  import Copy from './Copy.svelte'
  import Icon from './Icon.svelte'
  import Md from './Md.svelte'
  import Offer from './Offer.svelte'
  import Plan from './Plan.svelte'
  import Stream from './Stream.svelte'
  import { tr } from './lang.svelte.js'
  import { clock, fileKind, harness, size as bytes, span } from './lib.js'
  import { fold, ms, pop } from './motion.js'
  import { act, store } from './store.svelte.js'

  let { narrow = false } = $props()
  let id = $derived(store.view.chat)
  let chat = $derived(store.chat[id])
  let all = $derived(Object.values(store.message).filter((m) => m.chat === id))
  let shown = $state(60)
  let messages = $derived(all.slice(-shown))
  let run = $derived(store.leaderRun(id))
  let writing = $derived(run ? store.live[run.id]?.replace(/\bNOOP\b\s*$/, '') : '')
  let proposals = $derived(Object.values(store.proposal).filter((p) => p.chat === id && p.status === 'open'))
  let external = $derived(chat?.leader === 'external')

  let input = $state()
  let pane = $state()
  let stick = $state(true)
  /** What came after this was opened moves in; the rest is simply there. */
  let since = $state(0)
  const fresh = (m) => +new Date(m.at) > since
  let revising = $derived(store.view.revise)

  $effect(() => {
    id
    shown = 60
    stick = true
    since = untrack(() => store.now)
    store.view.revise = ''
  })
  $effect(() => {
    if (revising) input.focus()
  })
  let size = ''
  const measured = () => `${pane.scrollHeight} ${pane.clientHeight}`
  const bottom = () => {
    if (!pane) return
    size = measured()
    if (stick) pane.scrollTop = pane.scrollHeight
  }
  // Fonts, long answers and opened details change the height after the text is in; a turned phone and its keyboard change the pane.
  const follow = (n) => {
    const o = new ResizeObserver(bottom)
    o.observe(n)
    o.observe(n.parentElement)
    return () => o.disconnect()
  }
  // The browser moves the text by itself when the size changes. Only a move by the user means that they want to stay there.
  /** One last event may come while the page is being left. */
  const scrolled = () => pane && (measured() === size ? (stick = pane.scrollHeight - pane.scrollTop - pane.clientHeight < 60) : bottom())

  async function send(text, files) {
    const about = revising
    const to = id
    const [m, ver] = about.split(':')
    store.view.revise = ''
    stick = true
    bottom()
    const ok = m ? await act('mission.reject', { id: m, text, version: +ver }) : await act('chat.send', { chat: to, text, files })
    if (!ok && id === to) store.view.revise = about
    return !!ok
  }
  const down = () => pane.scrollTo({ top: pane.scrollHeight, behavior: ms(1) ? 'smooth' : 'auto' })
  let last = $derived(all.findLast((m) => m.from === 'user')?.text ?? '')
  const answer = (q, text) => text.trim() && act('question.answer', { id: q.id, text })
</script>

<section class="chat" class:narrow aria-label={tr`Conversation with the leader`}>
  {#if narrow || external}<header>
    <Avatar role="leader" size={30} busy={!!run} cli={run?.harness ?? ''} />
    <span class="who">
      <b>{tr`Leader`}</b>
      <small class="cut">
        {#if external}{tr`is led by an outside session`}
        {:else if run}{run.activity || tr`is thinking`}
        {:else}{chat?.leader_note ? tr`waits to go on` : tr`is listening`}{/if}
      </small>
    </span>
    {#if external}<button class="btn small" onclick={() => act('chat.release', { chat: id })}>{tr`Take back`}</button>{/if}
  </header>{/if}

  <div class="pane" bind:this={pane} onscroll={scrolled}><div class="log" {@attach follow}>
    {#if !all.length && store.fetching === id}<div class="wait" aria-label={tr`Loading…`}><span class="blank"></span><span class="blank"></span><span class="blank"></span></div>{/if}
    {#if all.length > shown}<button class="btn small quiet mid" onclick={() => (shown += 100)}>{tr`Older messages`}</button>{/if}
    {#each messages as m (m.id)}
      {#if m.kind === 'plan'}
        <Plan mission={store.mission[m.data.mission]} version={m.data.version} title={m.text} />
      {:else if m.kind === 'review'}
        {@const mi = store.mission[m.data.mission]}
        {@const on = mi?.status === 'in_review' && !mi.changes_requested}
        <article class="card" class:open={on} class:new={fresh(m)}>
          <div class="head"><small>{on ? tr`It is done, please have a look` : tr`Result`}</small><b>{mi?.title ?? ''}</b></div>
          <Md text={m.text} />
          {#if mi}<button class="btn {on ? 'main' : ''}" onclick={() => (store.view.review = mi.id)}><Icon name="eye" size={18} />{on ? tr`See the result` : tr`Look again`}</button>{/if}
        </article>
      {:else if m.kind === 'question'}
        {@const q = store.question[m.data.question]}
        {#if q}
          <article class="card" class:open={q.answer == null} class:new={fresh(m)}>
            <div class="head"><small>{tr`The leader asks you`}</small></div>
            <Md text={q.question} />
            {#if q.answer == null}
              {#if q.options.length}<div class="opts">{#each q.options as o}<button class="btn" onclick={() => answer(q, o)}>{o}</button>{/each}</div>{/if}
              <form class="row" onsubmit={(e) => { e.preventDefault(); answer(q, e.target.a.value) }}>
                <input class="field" name="a" placeholder={q.options.length ? tr`Or write your own answer` : tr`Your answer`} autocomplete="off" aria-label={tr`Answer`} /><button class="btn main">{tr`Send`}</button>
              </form>
            {:else}<p class="dim">{q.answer.startsWith(tr`(no longer needed`) ? q.answer.slice(1, -1) : tr`You answered: ${q.answer}`}</p>{/if}
          </article>
        {/if}
      {:else if m.from === 'system'}<p class="note">{m.text}</p>
      {:else}
        <article class={m.from} class:new={m.from === 'user' && fresh(m)}>
          {#if m.data?.files}<ul class="files">{#each m.data.files as f}<li title={f.name}><Icon name={fileKind(f.name) === 'image' ? 'image' : 'file'} size={16} /><span class="cut">{f.name}</span><small>{bytes(f.size)}</small></li>{/each}</ul>{/if}
          {#if m.text}<div class="text"><Md text={m.text} /></div>{/if}
          <div class="after"><time>{clock(m.at)}</time>{#if m.text}<Copy text={m.text} />{/if}</div>
        </article>
      {/if}
    {/each}
    {#each proposals as p (p.id)}<Offer proposal={p} />{/each}
    {#if run}
      <article class="leader" aria-live="polite">
        {#if writing}<Stream text={writing} />
        {:else}<p class="think" title={harness(run.harness).name}><Avatar role="leader" size={24} busy /><span class="shine cut">{run.activity || tr`is thinking`}</span><small class="num">{span(store.now - new Date(run.started))}</small></p>{/if}
      </article>
    {:else if chat?.leader_note && !external}
      <article class="card" role="status">
        <div class="head"><b>{tr`The work is kept and goes on by itself`}</b></div>
        {#if store.lacks}
          <p>{store.lacks === 'login' ? tr`The AI assistant on this computer needs you to sign in first.` : store.lacks === 'off' ? tr`Every AI assistant is switched off.` : tr`The team has no AI assistant to work with yet.`}</p>
          <button class="btn main" onclick={() => store.supply()}>{store.lacks === 'login' ? tr`Sign in` : store.lacks === 'off' ? tr`AI accounts` : tr`Install an assistant`}</button>
        {:else}
          <p>{chat.leader_note}</p>
          <button class="btn small" onclick={() => store.go('accounts')}><Icon name="key" size={16} />{tr`See AI accounts`}</button>
        {/if}
      </article>
    {/if}
  </div></div>

  <footer>
    {#if !stick}<button class="late" class:busy={!!run} transition:pop={{ y: 6, scale: 0.9 }} onclick={down} aria-label={tr`To the latest message`} title={tr`To the latest message`}><Icon name="down" size={17} /></button>{/if}
    {#if chat?.archived}<div class="mode away" transition:fold><span>{tr`This conversation was put away. Writing here brings it back.`}</span><button class="btn small quiet" onclick={() => act('chat.restore', { chat: id })}>{tr`Bring back`}</button></div>{/if}
    {#if revising}<div class="mode" transition:fold>{tr`You are commenting on the plan`}<button class="btn small quiet" onclick={() => (store.view.revise = '')}>{tr`Never mind`}</button></div>{/if}
    <Composer bind:this={input} {id} disabled={!chat} plain={!!revising} onsend={send} {last} onstop={run && !external ? () => act('chat.stop', { chat: id }) : null} placeholder={revising ? tr`What would you like to change?` : tr`Write to the leader`} label={tr`Message`} />
  </footer>
</section>

<style>
  .chat { display: flex; flex-direction: column; min-height: 0; height: 100%; }
  .chat.narrow { background: var(--panel); border-left: 1px solid var(--line); }
  header { display: flex; align-items: center; gap: 0.75rem; padding: 0 1rem; height: 3.6rem; border-bottom: 1px solid var(--line); flex: none; }
  .chat:not(.narrow) header, .chat:not(.narrow) .log, .chat:not(.narrow) footer > :global(:not(.late)) { width: min(54rem, 100%); margin-inline: auto; }
  .chat:not(.narrow) header { border: 0; }
  .who { flex: 1; min-width: 0; line-height: 1.35; }
  b { font-weight: 600; }
  .who small { display: block; color: var(--dim); font-size: var(--tiny); }
  .pane { flex: 1; overflow-y: auto; overscroll-behavior: contain; }
  .log { padding: 1.2rem 1rem 1.6rem; min-height: 100%; display: flex; flex-direction: column; gap: 0.9rem; }
  .wait { display: grid; gap: 0.8rem; }
  .wait .blank { height: 1.1rem; width: 72%; }
  .wait .blank:first-child { height: 2.6rem; width: 44%; justify-self: end; border-radius: 1rem; }
  .wait .blank:last-child { width: 55%; }
  .mid { align-self: center; }
  article { overflow-wrap: anywhere; min-width: 0; }
  .new { animation: rise 260ms var(--ease) backwards; }
  .user { align-self: flex-end; max-width: 84%; display: grid; justify-items: end; }
  .user .text { background: var(--raise); padding: 0.55rem 0.95rem; border-radius: 1.1rem 1.1rem 0.35rem 1.1rem; min-width: 0; }
  .after { display: flex; align-items: center; gap: 0.3rem; height: 1.8rem; margin-bottom: -0.7rem; opacity: 0; transition: opacity var(--mid); }
  .user .after { flex-direction: row-reverse; }
  article:hover .after, .after:focus-within { opacity: 1; }
  @media (hover: none) { .after { opacity: 1; } }
  time { font-size: var(--tiny); color: var(--dim); }
  .files { list-style: none; margin: 0 0 0.35rem; padding: 0; display: flex; flex-wrap: wrap; justify-content: flex-end; gap: 0.35rem; }
  .files li { display: flex; align-items: center; gap: 0.5rem; max-width: 18rem; padding: 0.35rem 0.7rem; border: 1px solid var(--line2); border-radius: 0.65rem; background: var(--panel); font-weight: 500; }
  .files small { color: var(--dim); font-size: var(--tiny); font-weight: 400; white-space: nowrap; }
  .note { font-size: var(--tiny); color: var(--dim); text-align: center; padding: 0 1rem; overflow-wrap: anywhere; }
  .card { padding: 0.9rem 1rem; display: grid; gap: 0.7rem; justify-items: start; }
  .card > :global(.md) { width: 100%; min-width: 0; }
  .narrow .card { background: var(--bg); }
  .card.open { border-color: color-mix(in srgb, var(--you) 60%, transparent); background: var(--you-soft); }
  .head small { display: block; color: var(--dim); font-size: var(--tiny); }
  .open .head small { color: var(--you-text); font-weight: 600; }
  .opts { display: flex; flex-wrap: wrap; gap: 0.5rem; }
  .opts .btn { white-space: normal; text-align: left; }
  form { width: 100%; }
  .think { display: flex; align-items: center; gap: 0.7rem; min-height: 2rem; animation: rise 260ms var(--ease); }
  .think small { color: var(--dim); font-size: var(--tiny); white-space: nowrap; }
  .shine { background: linear-gradient(90deg, var(--dim) 35%, var(--text) 50%, var(--dim) 65%) 0 0 / 250% 100%; background-clip: text; -webkit-text-fill-color: transparent; color: var(--dim); animation: shine 2.2s linear infinite; }
  @keyframes shine { from { background-position: 120% 0; } to { background-position: -30% 0; } }
  footer { position: relative; padding: 0.3rem 1rem 0.9rem; }
  /* What goes under the field fades out before it. */
  footer::before { content: ''; position: absolute; left: 0; right: 0.7rem; bottom: 100%; height: 1.4rem; background: linear-gradient(transparent, var(--bg)); pointer-events: none; }
  .narrow footer::before { background: linear-gradient(transparent, var(--panel)); }
  .chat .late { position: absolute; left: 50%; bottom: calc(100% + 0.6rem); margin-left: -1.1rem; width: 2.2rem; height: 2.2rem; border-radius: 50%; display: grid; place-items: center; background: var(--panel); border: 1px solid var(--line2); box-shadow: var(--far); color: var(--soft); z-index: 2; }
  .late:hover { color: var(--text); background: var(--raise); }
  .late.busy { color: var(--run); }
  .mode { display: flex; align-items: center; justify-content: space-between; color: var(--you-text); font-weight: 600; font-size: 0.9rem; padding: 0 0.2rem 0.3rem; }
  .away { color: var(--soft); gap: 0.6rem; }
</style>
