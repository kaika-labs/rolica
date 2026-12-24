<script>
  import { flip } from 'svelte/animate'
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  import { tr } from './lang.svelte.js'
  import { ago, missionState, open, plain } from './lib.js'
  import { act, store } from './store.svelte.js'

  let { onadd } = $props()
  let text = $state('')
  let where = $state('desk')
  let busy = $state(false)
  let input = $state()

  const hour = new Date().getHours()
  const hello = hour < 11 ? tr`Good morning` : hour < 13 ? tr`Good day` : hour < 18 ? tr`Good afternoon` : tr`Good evening`
  let yours = $derived(store.yours().sort((a, b) => (a.at < b.at ? 1 : -1)))
  let doing = $derived(store.missions().filter((m) => open(m) && !missionState(m).yours))
  let done = $derived(store.missions().filter((m) => m.status === 'merged').slice(0, 6))

  const IDEAS = [
    ['writer', tr`Help me write a letter`, tr`Help me write a letter that invites parents to a school meeting, in a warm tone, about half a page. Ask me for the date and time if you need them.`],
    ['researcher', tr`Compare before buying`, tr`Compare 3 air purifiers for a room of 25 square metres, none of them expensive, in a table with sources.`],
    ['operator', tr`Tidy the Downloads folder`, tr`Look at my Downloads folder and sort the files into folders by type. Do not delete anything.`],
    ['data-analyst', tr`Analyse a table of figures`, tr`I have an Excel file with sales figures. Find the main trends and draw charts. Ask me where the file is.`],
    ['translator', tr`Translate a document`, tr`Translate a document into English and keep its layout. Ask me where the file is.`],
    ['dev', tr`Make a website`, tr`Make a website for a small cafe, with a menu and a map, that looks good on a phone.`],
  ]
  async function send() {
    const t = text.trim()
    if (!t || busy) return
    busy = true
    if (await act('chat.send', { project: where, text: t })) {
      text = ''
      store.openProject(where, '')
    }
    busy = false
  }
  function key(e) {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault()
      send()
    }
  }
  function pick(t) {
    text = t
    input.focus()
  }
  function go(y) {
    if (y.kind === 'in_review') store.openMission(y.id), (store.view.review = y.id)
    else if (y.mission) store.openMission(y.id)
    else store.openProject(y.project)
  }
  const ASK = { question: tr`Reply`, awaiting_approval: tr`See the plan`, in_review: tr`See the result`, proposal: tr`Decide` }
  const WHAT = { question: tr`The leader asks you`, awaiting_approval: tr`A plan waits for your approval`, in_review: tr`Done, waits for you to look`, proposal: tr`A suggestion waits for your decision` }
  const name = (id) => (id === 'desk' ? tr`General work` : store.project[id]?.name)
  const cast = (m) => {
    const seen = new Map()
    for (const t of store.tasks(m.id)) {
      const busy = ['running', 'integrating'].includes(t.status)
      if (!seen.has(t.role) || busy) seen.set(t.role, { role: t.role, busy })
    }
    return [...seen.values()].slice(0, 6)
  }
  const held = $derived(store.projects.filter((p) => p.leader_note && p.leader !== 'external'))
  const now = (m) => {
    const t = store.tasks(m.id)
    const r = t.filter((x) => x.status === 'running')
    if (m.paused) return tr`Paused`
    if (!r.length) return missionState(m).text
    return r.length === 1 ? r[0].title : tr`${r[0].title} and ${r.length - 1} more {1:task|tasks}`
  }
  const part = (m) => {
    const t = store.tasks(m.id)
    return [t.filter((x) => ['done', 'cancelled'].includes(x.status)).length, t.length]
  }
</script>

<div class="page"><div class="home">
  <section class="ask">
    <h1>{tr`${hello}. What would you like the team to do?`}</h1>
    <div class="box">
      <!-- svelte-ignore a11y_autofocus -->
      <textarea bind:this={input} bind:value={text} onkeydown={key} rows="3" autofocus placeholder={tr`Write as if to a helper. For example: draft a 3 minute speech for a graduation`} aria-label={tr`The work you want to hand over`}></textarea>
      <div class="bar">
        <label class="where"><Icon name={where === 'desk' ? 'chat' : 'folder'} size={18} /><span class="sr">{tr`Work in`}</span>
          <select bind:value={where} onchange={(e) => e.target.value === '+' && ((where = 'desk'), onadd())}>
            {#each store.projects as p (p.id)}<option value={p.id}>{p.kind === 'desk' ? tr`No project` : p.name}</option>{/each}
            <option value="+">{tr`Add a project…`}</option>
          </select>
        </label>
        <span class="grow"></span>
        <button class="btn main big" disabled={!text.trim() || busy} onclick={send}>{tr`Hand over`}<Icon name="send" size={18} /></button>
      </div>
    </div>
    {#if !text}
      <div class="ideas">
        {#each IDEAS as [role, title, t] (title)}<button onclick={() => pick(t)}><Avatar {role} size={32} /><span>{title}</span></button>{/each}
      </div>
    {/if}
  </section>

  {#if store.lacks}
    <section>
      <button class="card your" onclick={() => store.welcome()}>
        <span class="grow"><b>{store.lacks === 'login' ? tr`The AI assistant needs you to sign in` : tr`The team has no AI assistant yet`}</b><small>{store.lacks === 'login' ? tr`Once you have signed in, the team can start.` : tr`The team needs at least one assistant. Rolica installs it for you, and you can try it without an account.`}</small></span>
        <span class="btn main">{store.lacks === 'login' ? tr`Sign in` : tr`Install an assistant`}</span>
      </button>
    </section>
  {/if}

  {#if store.meta.blocked}
    <section>
      <h2>{tr`Needs your consent first`}</h2>
      <button class="card your" onclick={() => store.go('settings')}>
        <span class="grow"><b>{tr`This computer cannot keep the team inside its work folder`}</b><small>{tr`The team could change files elsewhere on this computer. Rolica only lets it run once you switch on the first item under How the team works.`}</small></span>
        <span class="btn main">{tr`Open settings`}</span>
      </button>
    </section>
  {/if}

  {#if held.length && !store.lacks}
    <section>
      <h2>{tr`Kept, goes on by itself`}</h2>
      {#each held as p (p.id)}
        <button class="card job" onclick={() => store.openProject(p.id)}>
          <span class="grow"><b>{name(p.id)}</b><small>{p.leader_note}</small></span>
        </button>
      {/each}
    </section>
  {/if}

  {#if yours.length}
    <section>
      <h2>{tr`Waiting for you`}</h2>
      {#each yours as y (y.id)}
        <button class="card your" animate:flip={{ duration: 250 }} onclick={() => go(y)}>
          <span class="grow"><small>{WHAT[y.kind]} · {name(y.project)}</small><b>{plain(y.text)}</b></span>
          <span class="btn main">{ASK[y.kind]}</span>
        </button>
      {/each}
    </section>
  {/if}

  {#if doing.length}
    <section>
      <h2>{tr`The team is working`}</h2>
      {#each doing as m (m.id)}
        {@const [a, b] = part(m)}
        <button class="card job" animate:flip={{ duration: 250 }} onclick={() => store.openMission(m.id)}>
          <span class="cast">{#each cast(m) as c (c.role)}<Avatar role={c.role} busy={c.busy && !m.paused} size={38} title={store.role(c.role)?.title ?? c.role} />{/each}</span>
          <span class="grow"><b class="cut">{m.title}</b><small class="cut">{now(m)}</small></span>
          <span class="meter" aria-label={tr`${a} of ${b} tasks done`}><small class="num">{tr`${a}/${b} tasks`}</small><i><u style:width="{b ? (100 * a) / b : 0}%"></u></i></span>
        </button>
      {/each}
    </section>
  {/if}

  {#if done.length}
    <section>
      <h2>{tr`Finished lately`}</h2>
      <div class="done">
        {#each done as m (m.id)}
          <button class="card" onclick={() => (store.openMission(m.id), (store.view.review = m.id))}><Icon name={m.undone ? 'undo' : 'check'} size={18} /><span class="grow"><b class="cut">{m.title}</b><small class="cut">{name(m.project)} · {ago(m.finished ?? m.updated, store.now)}</small></span></button>
        {/each}
      </div>
    </section>
  {/if}
</div></div>

<style>
  .page > .home { max-width: 52rem; padding-top: clamp(1.6rem, 9vh, 6rem); display: grid; grid-template-columns: minmax(0, 1fr); gap: 2.4rem; }
  h1 { font-size: clamp(1.6rem, 3vw, 2.15rem); font-weight: 700; margin-bottom: 1.1rem; }
  .page h2 { margin: 0 0 0.65rem; }
  section { display: grid; grid-template-columns: minmax(0, 1fr); min-width: 0; }
  section > .card { margin-bottom: 0.6rem; }
  .box { background: var(--panel); border: 1.5px solid var(--line2); border-radius: 1.25rem; box-shadow: 0 0.7rem 2.4rem var(--shade); transition: border-color 0.2s; }
  .box:focus-within { border-color: var(--you); }
  textarea { display: block; width: 100%; border: 0; background: none; outline: none; resize: none; padding: 1.15rem 1.3rem 0.3rem; font-size: 1.12rem; line-height: 1.55; field-sizing: content; min-height: 5.6rem; max-height: 40vh; }
  textarea::placeholder { color: var(--dim); }
  .bar { display: flex; align-items: center; gap: 0.6rem; padding: 0.6rem 0.7rem 0.7rem; }
  .where { display: flex; align-items: center; gap: 0.5rem; color: var(--soft); padding: 0 0.7rem; border-radius: 0.7rem; min-height: 2.6rem; min-width: 0; }
  .where:hover { background: var(--raise); }
  .where:has(:focus-visible) { outline: 3px solid color-mix(in srgb, var(--you) 75%, transparent); }
  .where select { background: none; border: 0; outline: none; cursor: pointer; font-weight: 500; max-width: 17rem; min-width: 0; text-overflow: ellipsis; }
  option { background: var(--panel); }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
  .ideas { display: grid; grid-template-columns: repeat(3, 1fr); gap: 0.55rem; margin-top: 1rem; }
  .ideas button { display: flex; align-items: center; gap: 0.75rem; padding: 0.55rem 0.7rem; border-radius: 0.85rem; font-weight: 500; font-size: 0.94rem; line-height: 1.35; color: var(--soft); transition: background 0.15s, color 0.15s; }
  .ideas button:hover { background: var(--panel); color: var(--text); }
  .your, .job, .done .card { display: flex; align-items: center; gap: 1rem; padding: 0.9rem 1.1rem; width: 100%; transition: border-color 0.15s, transform 0.2s var(--ease); }
  .your { border-color: color-mix(in srgb, var(--you) 65%, transparent); background: var(--you-soft); }
  .your b { display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .job:hover, .your:hover, .done .card:hover { border-color: var(--line2); transform: translateY(-1px); }
  .your:hover { border-color: var(--you); }
  b { font-weight: 600; display: block; }
  small { display: block; color: var(--dim); font-size: 0.88rem; }
  .your small { color: var(--you-text); }
  .cast { display: flex; gap: 0.4rem; }
  .meter { width: 6.5rem; flex: none; display: grid; gap: 0.35rem; text-align: right; }
  .meter i { height: 0.4rem; border-radius: 0.3rem; background: var(--lift); overflow: hidden; }
  .meter u { display: block; height: 100%; background: var(--run); border-radius: inherit; transition: width 0.7s var(--ease); }
  .done { display: grid; grid-template-columns: 1fr 1fr; gap: 0.6rem; min-width: 0; }
  .done .card { min-width: 0; color: var(--ok); gap: 0.8rem; }
  .done b { color: var(--text); }
  @container (max-width: 53.75rem) { .ideas { grid-template-columns: 1fr 1fr; } .done { grid-template-columns: 1fr; } .meter { display: none; } .bar .where select { max-width: 8.5rem; } .your { flex-wrap: wrap; } }
  @container (max-width: 30rem) { .bar { flex-wrap: wrap; } .where { flex: 1 1 100%; } .bar .where select { max-width: none; flex: 1; } .bar :global(.btn) { flex: 1; } .cast { display: none; } .ideas { grid-template-columns: 1fr; } }
</style>
