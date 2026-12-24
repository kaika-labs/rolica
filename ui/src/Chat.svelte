<script>
  import { tick } from 'svelte'
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  import Md from './Md.svelte'
  import Offer from './Offer.svelte'
  import Plan from './Plan.svelte'
  import { tr } from './lang.svelte.js'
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
  const scrolled = () => (measured() === size ? (stick = pane.scrollHeight - pane.scrollTop - pane.clientHeight < 60) : bottom())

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

<section class="chat" class:narrow aria-label={tr`Conversation with the leader`}>
  <header>
    <Avatar role="leader" size={38} busy={!!run} cli={run?.harness ?? ''} />
    <span class="who">
      <b>{tr`Leader`}</b>
      <small class="cut">
        {#if external}{tr`is led by an outside session`}
        {:else if run}{run.activity || tr`is thinking`}
        {:else}{project?.leader_note ? tr`waits to go on` : tr`is listening`}{/if}
      </small>
    </span>
    {#if run}<button class="btn small" onclick={() => act('chat.stop', { project: project.id })} title={tr`Stop this answer`}><Icon name="stop" size={15} />{tr`Stop`}</button>{/if}
    {#if external}<button class="btn small" onclick={() => act('chat.release', { project: project.id })}>{tr`Take back`}</button>{/if}
  </header>

  <div class="pane" bind:this={pane} onscroll={scrolled}><div class="log" {@attach follow}>
    {#if all.length > shown}<button class="btn small quiet mid" onclick={() => (shown += 100)}>{tr`Older messages`}</button>{/if}
    {#if !all.length && project}
      <div class="hello">
        <p>{tr`${project.kind === 'desk' ? tr`Just say what you need. Any kind of work is fine.` : tr`This is the project ${project.name}.`} The leader looks into it, picks fitting people and shows you a plan to approve before anything starts.`}</p>
      </div>
    {/if}
    {#each messages as m (m.id)}
      {#if m.kind === 'plan'}
        <Plan mission={store.mission[m.data.mission]} version={m.data.version} title={m.text} />
      {:else if m.kind === 'review'}
        {@const mi = store.mission[m.data.mission]}
        {@const on = mi?.status === 'in_review' && !mi.changes_requested}
        <article class="card" class:open={on}>
          <div class="head"><small>{on ? tr`It is done, please have a look` : tr`Result`}</small><b>{mi?.title ?? ''}</b></div>
          <Md text={m.text} />
          {#if mi}<button class="btn {on ? 'main' : ''}" onclick={() => (store.view.review = mi.id)}><Icon name="eye" size={18} />{on ? tr`See the result` : tr`Look again`}</button>{/if}
        </article>
      {:else if m.kind === 'question'}
        {@const q = store.question[m.data.question]}
        {#if q}
          <article class="card" class:open={q.answer == null}>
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
        <div class="head"><b>{tr`The work is kept and goes on by itself`}</b></div>
        {#if store.lacks}
          <p>{store.lacks === 'login' ? tr`The AI assistant on this computer needs you to sign in first.` : tr`The team has no AI assistant to work with yet.`}</p>
          <button class="btn main" onclick={() => store.welcome()}>{store.lacks === 'login' ? tr`Sign in` : tr`Install an assistant`}</button>
        {:else}
          <p>{project.leader_note}</p>
          <button class="btn small" onclick={() => store.go('accounts')}><Icon name="key" size={16} />{tr`See AI accounts`}</button>
        {/if}
      </article>
    {/if}
  </div></div>

  <footer>
    {#if revising}<div class="mode">{tr`You are commenting on the plan`}<button class="btn small quiet" onclick={() => (store.view.revise = '')}>{tr`Never mind`}</button></div>{/if}
    <div class="box">
      <textarea bind:this={input} bind:value={draft} onkeydown={key} rows="1" disabled={!project} placeholder={revising ? tr`What would you like to change?` : tr`Write to the leader`} aria-label={tr`Message`}></textarea>
      <button class="go" onclick={send} disabled={!draft.trim()} aria-label={tr`Send`}><Icon name="send" size={20} /></button>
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
