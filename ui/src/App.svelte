<script>
  import Accounts from './Accounts.svelte'
  import Folder from './Folder.svelte'
  import Home from './Home.svelte'
  import Icon from './Icon.svelte'
  import Kit from './Kit.svelte'
  import Result from './Result.svelte'
  import Settings from './Settings.svelte'
  import Setup from './Setup.svelte'
  import Team from './Team.svelte'
  import Work from './Work.svelte'
  import { lang, tr } from './lang.svelte.js'
  import { harness, left, missionState, windowName } from './lib.js'
  import { get, store } from './store.svelte.js'

  let v = $derived(store.view)
  let adding = $state(false)
  let loading = $state(false)
  let later = $state(false)
  let waiting = $derived(store.yours().length)
  let clis = $derived(Object.values(store.harness).filter((h) => h.installed && h.status !== 'disabled'))
  /** The setup stays until the user leaves it, also when one of several assistants is ready. Right after a start they are still being checked. */
  $effect(() => {
    if (store.setup && !store.setup.ready && !later && !store.setup.pieces.some((p) => p.kind === 'cli' && p.state === 'checking')) store.first = true
  })

  $effect(() => {
    document.title = waiting ? `(${waiting}) Rolica` : 'Rolica'
  })
  const progress = (m) => {
    const t = store.tasks(m.id)
    return m.status === 'merged' ? 1 : t.length ? t.filter((x) => ['done', 'cancelled'].includes(x.status)).length / t.length : 0
  }
  async function older() {
    loading = true
    await store.olderMissions(v.project).catch((e) => store.toast(e.message))
    loading = false
  }
  // Limits on one model leave the others free.
  const worst = (h) => ((all) => (all.length ? Math.min(...all.map(left)) : null))(h.windows.filter((w) => !/_(hour|day)_/.test(w.name)))
  const about = (h) => {
    const n = harness(h.name).name
    if (h.status === 'login') return tr`${n}: please sign in`
    if (h.status === 'limited') return tr`${n}: no turns left for now`
    return `${n}: ${h.windows.map((w) => tr`${windowName(w.name)}: ${left(w)}% left`).join(', ') || tr`ready`}`
  }
  let PAGES = $derived([['team', tr`Team`, 'team'], ['kit', tr`Toolbox`, 'box'], ['accounts', tr`AI accounts`, 'key'], ['settings', tr`Settings`, 'system']])
</script>

{#key lang.code}
{#if store.denied}
  <div class="shut"><img src="/icon.svg" alt="" /><h1>{tr`Open Rolica from its icon`}</h1><p>{tr`This window is not allowed in yet. Close it, then press the Rolica icon in your list of apps, or type this in a terminal window:`} <code>rolica</code></p></div>
{:else if store.ready && store.first}
  <Setup onlater={() => ((later = true), (store.first = false))} />
{:else if store.ready}
  <div class="app">
    <nav class="rail" aria-label={tr`Navigation`}>
      <div class="brand"><img src="/icon.svg" alt="" /><b>Rolica</b></div>
      <button class="to" class:on={v.page === 'home'} aria-current={v.page === 'home' ? 'page' : undefined} onclick={() => store.go('home')} title={tr`Home`}>
        <Icon name="home" size={20} /><span class="cut grow">{tr`Home`}</span>{#if waiting}<span class="badge num" title={tr`Waiting for you`}>{waiting}</span>{/if}
      </button>
      <div class="list">
        <h2>{tr`Places of work`}</h2>
        {#each store.projects as p (p.id)}
          {@const n = store.yours(p.id).length}
          {@const here = v.page === 'work' && p.id === v.project}
          <button class="to" class:on={here && !v.mission} class:here onclick={() => store.openProject(p.id)} title={p.kind === 'desk' ? tr`Work without a project` : p.path}>
            <Icon name={p.kind === 'desk' ? 'chat' : 'folder'} size={19} /><span class="cut grow">{p.kind === 'desk' ? tr`General work` : p.name}</span>{#if n}<span class="badge num">{n}</span>{/if}
          </button>
          {#if here}
            {#each store.missions(p.id) as m (m.id)}
              {@const s = missionState(m)}
              <button class="mis" class:on={m.id === v.mission} onclick={() => store.openMission(m.id)} title={s.text}>
                <i style:--p="{progress(m) * 360}deg" style:--c={s.color}></i><span class="cut">{m.title}</span>
              </button>
            {/each}
            {#if store.older[p.id]}<button class="mis dim" disabled={loading} onclick={older}><Icon name="more" size={14} /><span class="cut">{tr`Older`}</span></button>{/if}
          {/if}
        {/each}
        <button class="to add" onclick={() => (adding = true)} title={tr`Add a project`}><Icon name="plus" size={19} /><span class="cut">{tr`Add a project`}</span></button>
      </div>
      <div class="pages">
        {#each PAGES as [k, name, icon]}
          <button class="to" class:on={v.page === k} aria-current={v.page === k ? 'page' : undefined} onclick={() => store.go(k)} title={name}><Icon name={icon} size={20} /><span class="cut">{name}</span></button>
        {/each}
        {#if clis.length}
          <button class="quota" onclick={() => store.go('accounts')} aria-label={tr`Turns left: ${clis.map(about).join('; ')}`}>
            {#each clis as h (h.name)}
              {@const n = worst(h)}
              <span class:out={['limited', 'login', 'blocked'].includes(h.status)} style:--c={harness(h.name).color} title={about(h)}>
                <b>{harness(h.name).mark}</b><i><u style:width="{h.status === 'ok' ? (n ?? 100) : 0}%"></u></i>
              </span>
            {/each}
          </button>
        {/if}
      </div>
    </nav>
    <main>
      {#key v.page}<div class="view">
        {#if v.page === 'home'}<Home onadd={() => (adding = true)} />
        {:else if v.page === 'work'}<Work />
        {:else if v.page === 'team'}<Team />
        {:else if v.page === 'kit'}<Kit />
        {:else if v.page === 'accounts'}<Accounts />
        {:else}<Settings />{/if}
      </div>{/key}
    </main>
  </div>
  {#if v.review && store.mission[v.review]}<Result mission={store.mission[v.review]} onclose={() => (v.review = '')} />{/if}
  {#if adding}<Folder onclose={() => (adding = false)} />{/if}
{/if}

{#if !store.online && !store.denied}
  <div class="lost" class:first={!store.ready} role="status">{store.ready ? tr`Lost the connection to Rolica, connecting again…` : tr`Connecting to Rolica…`}</div>
{/if}
<div class="toasts" role="status">
  {#each store.toasts as t (t.id)}<button class:bad={t.bad} onclick={() => (store.toasts = store.toasts.filter((x) => x.id !== t.id))}><Icon name={t.bad ? 'warn' : 'check'} size={18} />{t.text}</button>{/each}
</div>
{/key}

<style>
  .app { height: 100%; display: grid; grid-template-columns: 15.5rem minmax(0, 1fr); }
  .rail { display: flex; flex-direction: column; min-height: 0; overflow-y: auto; padding: 0.7rem 0.65rem 0.6rem; background: var(--panel); border-right: 1px solid var(--line); }
  .brand { display: flex; align-items: center; gap: 0.65rem; padding: 0.3rem 0.55rem 0.9rem; }
  .brand img { width: 1.9rem; height: 1.9rem; }
  .brand b { font-size: 1.2rem; font-weight: 700; letter-spacing: -0.03em; }
  .list { flex: 1; overflow-y: auto; min-height: 6.2rem; margin: 0.4rem 0; }
  .rail > :not(.list) { flex: none; }
  h2 { font-size: 0.82rem; font-weight: 600; color: var(--dim); padding: 0.75rem 0.7rem 0.3rem; }
  .to, .mis { display: flex; align-items: center; gap: 0.7rem; width: 100%; min-height: 2.45rem; padding: 0 0.7rem; border-radius: 0.65rem; color: var(--soft); font-weight: 500; font-size: 0.96rem; transition: background 0.12s; }
  .to:hover, .mis:hover { background: var(--raise); }
  .to.here { color: var(--text); font-weight: 600; }
  .on, .to.on { background: var(--lift); color: var(--text); }
  .mis { min-height: 2.05rem; padding-left: 1.05rem; font-size: 0.9rem; font-weight: 400; }
  .mis i { width: 0.8rem; height: 0.8rem; border-radius: 50%; flex: none; background: conic-gradient(var(--c) var(--p), color-mix(in srgb, var(--c) 26%, transparent) 0); }
  .add { color: var(--dim); }
  .badge { min-width: 1.4rem; height: 1.4rem; border-radius: 0.7rem; padding: 0 0.4rem; background: var(--you); color: var(--you-ink); font-size: 0.8rem; font-weight: 700; display: grid; place-items: center; flex: none; }
  .pages { border-top: 1px solid var(--line); padding-top: 0.5rem; }
  .quota { display: flex; flex-wrap: wrap; gap: 0.4rem; width: 100%; margin-top: 0.4rem; padding: 0.55rem 0.7rem; border-radius: 0.65rem; }
  .quota:hover { background: var(--raise); }
  .quota span { display: grid; gap: 0.22rem; width: 2rem; justify-items: center; }
  .quota b { font-size: 0.82rem; font-weight: 700; color: var(--c); line-height: 1; }
  .quota i { width: 100%; height: 0.3rem; border-radius: 0.2rem; background: var(--lift); overflow: hidden; }
  .quota u { display: block; height: 100%; border-radius: inherit; background: var(--c); transition: width 0.6s var(--ease); }
  .quota .out { opacity: 0.45; }
  main { min-width: 0; min-height: 0; }
  .view { height: 100%; animation: come 0.28s var(--ease); }
  @keyframes come { from { opacity: 0; transform: translateY(0.4rem); } }
  .shut { height: 100%; display: grid; place-content: center; justify-items: center; gap: 0.9rem; text-align: center; padding: 2rem; }
  .shut img { width: 4rem; height: 4rem; }
  .shut h1 { font-size: 1.5rem; font-weight: 700; }
  .shut p { max-width: 30rem; color: var(--soft); }
  .lost { position: fixed; top: 0; left: 50%; transform: translateX(-50%); background: var(--bad); color: light-dark(#fff, #2b0c07); font-weight: 600; padding: 0.4rem 1.2rem; border-radius: 0 0 0.7rem 0.7rem; z-index: 60; }
  .lost.first { background: var(--lift); color: var(--text); animation: come 0.2s 1.5s backwards; }
  .toasts { position: fixed; left: 50%; bottom: 1.6rem; transform: translateX(-50%); display: grid; gap: 0.5rem; z-index: 70; width: min(36rem, 92vw); justify-items: center; }
  /* Never over the buttons that lead elsewhere. */
  .app ~ .toasts { left: calc(50% + 7.75rem); width: min(36rem, 100vw - 17.5rem); }
  .toasts button { display: flex; gap: 0.7rem; align-items: center; background: var(--panel); border: 1px solid var(--line2); border-radius: 0.8rem; padding: 0.7rem 1.1rem; box-shadow: 0 0.8rem 2.2rem var(--shade); animation: rise 0.3s var(--ease); overflow-wrap: anywhere; color: var(--ok); }
  .toasts button.bad { border-color: var(--bad); color: var(--bad); }
  @container (max-width: 53.75rem) {
    .app { grid-template-columns: 3.9rem minmax(0, 1fr); }
    .app ~ .toasts { left: calc(50% + 1.95rem); width: min(36rem, 100vw - 4.9rem); }
    .rail { padding-inline: 0.45rem; }
    .brand b, .to .cut, .mis, h2, .quota { display: none; }
    .to { justify-content: center; padding: 0; position: relative; min-height: 2.9rem; }
    .badge { position: absolute; top: 0.1rem; right: 0.05rem; min-width: 1.15rem; height: 1.15rem; font-size: 0.68rem; }
  }
</style>
