<script>
  import { flip } from 'svelte/animate'
  import Avatar from './Avatar.svelte'
  import Composer from './Composer.svelte'
  import Icon from './Icon.svelte'
  import { tr } from './lang.svelte.js'
  import { ago, missionState, open, plain } from './lib.js'
  import { placed, titled } from './chats.js'
  import { fold, move } from './motion.js'
  import { act, store } from './store.svelte.js'

  let { onadd } = $props()
  let input = $state()
  let place = $derived(store.project[store.where])
  $effect(() => {
    store.asked
    input?.focus()
  })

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
  async function send(text, files) {
    const r = await act('chat.send', { project: store.where, text, files })
    if (r) store.openChat(r.chat)
    return !!r
  }
  function go(y) {
    if (y.kind === 'in_review') store.openMission(y.id), (store.view.review = y.id)
    else if (y.mission) store.openMission(y.id)
    else store.openChat(y.chat)
  }
  const ASK = { question: tr`Reply`, awaiting_approval: tr`See the plan`, in_review: tr`See the result`, proposal: tr`Decide` }
  const WHAT = { question: tr`The leader asks you`, awaiting_approval: tr`A plan waits for your approval`, in_review: tr`Done, waits for you to look`, proposal: tr`A suggestion waits for your decision` }
  const name = (id) => placed(store.project[id])
  const cast = (m) => {
    const seen = new Map()
    for (const t of store.tasks(m.id)) {
      const busy = ['running', 'integrating'].includes(t.status)
      if (!seen.has(t.role) || busy) seen.set(t.role, { role: t.role, busy })
    }
    return [...seen.values()].slice(0, 6)
  }
  const held = $derived(store.chats().filter((c) => c.leader_note && c.leader !== 'external'))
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
    <h1>{place && place.kind !== 'desk' ? tr`What would you like the team to do in ${place.name}?` : tr`${hello}. What would you like the team to do?`}</h1>
    <Composer bind:this={input} id="" large rows={3} onsend={send} send={tr`Hand over`} placeholder={tr`Write as if to a helper. For example: draft a 3 minute speech for a graduation`} label={tr`The work you want to hand over`}>
      {#snippet below()}
        <label class="where"><Icon name={store.where === 'desk' ? 'chat' : 'folder'} size={16} /><span class="sr">{tr`Work in`}</span>
          <select bind:value={() => store.where, (v) => (v === '+' ? onadd() : (store.where = v))}>
            {#each store.projects as p (p.id)}<option value={p.id}>{p.kind === 'desk' ? tr`No project` : p.name}</option>{/each}
            <option value="+">{tr`Add a project…`}</option>
          </select>
        </label>
      {/snippet}
    </Composer>
    {#if !store.drafts['']}
      <div class="ideas" transition:fold>
        {#each IDEAS as [role, title, t] (title)}<button onclick={() => input.focus(t)}><Avatar {role} size={26} /><span>{title}</span></button>{/each}
      </div>
    {/if}
  </section>

  {#if store.lacks}
    <section>
      <button class="card your" onclick={() => store.supply()}>
        <span class="grow"><b>{store.lacks === 'login' ? tr`The AI assistant needs you to sign in` : store.lacks === 'off' ? tr`Every AI assistant is switched off.` : tr`The team has no AI assistant yet`}</b><small>{store.lacks === 'login' ? tr`Once you have signed in, the team can start.` : store.lacks === 'off' ? tr`Switch one on again and the team can go on.` : tr`The team needs at least one assistant. Rolica installs it for you, and you can try it without an account.`}</small></span>
        <span class="btn main">{store.lacks === 'login' ? tr`Sign in` : store.lacks === 'off' ? tr`AI accounts` : tr`Install an assistant`}</span>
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
      {#each held as c (c.id)}
        <button class="card job" onclick={() => store.openChat(c.id)}>
          <span class="grow"><b class="cut">{titled(c)}</b><small>{c.leader_note}</small></span>
        </button>
      {/each}
    </section>
  {/if}

  {#if yours.length}
    <section>
      <h2>{tr`Waiting for you`}</h2>
      {#each yours as y (y.id)}
        <button class="card your" animate:flip={move} transition:fold onclick={() => go(y)}>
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
        <button class="card job" animate:flip={move} transition:fold onclick={() => store.openMission(m.id)}>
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
  .page > .home { max-width: 54rem; padding-top: clamp(1.6rem, 13vh, 9rem); display: grid; grid-template-columns: minmax(0, 1fr); gap: 2.2rem; }
  h1 { font-size: clamp(1.5rem, 2.8vw, 2rem); font-weight: 600; margin-bottom: 1.1rem; text-align: center; text-wrap: balance; }
  .page h2 { margin: 0 0 0.6rem; }
  section { display: grid; grid-template-columns: minmax(0, 1fr); min-width: 0; }
  section > .card { margin-bottom: 0.5rem; }
  .where { display: flex; align-items: center; gap: 0.5rem; color: var(--soft); padding: 0 0.7rem; border-radius: 0.8rem; min-height: 2.35rem; min-width: 0; transition: background var(--fast); }
  .where:hover { background: var(--raise); }
  .where:has(:focus-visible) { outline: 2px solid var(--run); }
  .where select { background: none; border: 0; outline: none; cursor: pointer; font-weight: 500; max-width: 17rem; min-width: 0; text-overflow: ellipsis; }
  option { background: var(--panel); }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
  .ideas { display: flex; flex-wrap: wrap; justify-content: center; gap: 0.5rem; margin-top: 1rem; }
  .ideas button { display: flex; align-items: center; gap: 0.6rem; padding: 0.3rem 0.95rem 0.3rem 0.4rem; border: 1px solid var(--line); border-radius: 0.8rem; font-weight: 500; color: var(--soft); transition: background var(--fast), color var(--fast), border-color var(--fast), transform var(--mid) var(--ease); }
  .ideas button:hover { background: var(--raise); border-color: var(--line2); color: var(--text); transform: translateY(-1px); }
  .your, .job, .done .card { display: flex; align-items: center; gap: 0.95rem; padding: 0.75rem 0.95rem; width: 100%; transition: border-color var(--fast), box-shadow var(--mid), transform var(--mid) var(--ease); }
  .your { border-color: color-mix(in srgb, var(--you) 65%, transparent); background: var(--you-soft); }
  .your b { display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .job:hover, .your:hover, .done .card:hover { border-color: var(--line2); box-shadow: 0 0.35rem 1.1rem var(--shade); transform: translateY(-1px); }
  .your:hover { border-color: var(--you); }
  b { font-weight: 600; display: block; }
  small { display: block; color: var(--dim); font-size: 0.88rem; }
  .your small { color: var(--you-text); }
  .cast { display: flex; gap: 0.4rem; }
  .meter { width: 6.5rem; flex: none; display: grid; gap: 0.35rem; text-align: right; }
  .meter i { height: 0.3rem; border-radius: 0.3rem; background: var(--lift); overflow: hidden; }
  .meter u { display: block; height: 100%; background: var(--run); border-radius: inherit; transition: width 0.7s var(--ease); }
  .done { display: grid; grid-template-columns: 1fr 1fr; gap: 0.6rem; min-width: 0; }
  .done .card { min-width: 0; color: var(--ok); gap: 0.8rem; }
  .done b { color: var(--text); }
  @container (max-width: 53.75rem) { .done { grid-template-columns: 1fr; } .meter { display: none; } .where select { max-width: 8.5rem; } .your { flex-wrap: wrap; } }
  @container (max-width: 30rem) { .cast { display: none; } .where { padding: 0 0.3rem; } .where select { max-width: 7rem; } }
</style>
