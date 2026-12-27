<script>
  import Accounts from './Accounts.svelte'
  import Folder from './Folder.svelte'
  import Home from './Home.svelte'
  import Grip from './Grip.svelte'
  import Icon from './Icon.svelte'
  import Keys from './Keys.svelte'
  import Kit from './Kit.svelte'
  import Palette from './Palette.svelte'
  import Rail from './Rail.svelte'
  import Result from './Result.svelte'
  import Settings from './Settings.svelte'
  import Setup from './Setup.svelte'
  import Talks from './Talks.svelte'
  import Team from './Team.svelte'
  import Uninstall from './Uninstall.svelte'
  import Update from './Update.svelte'
  import Work from './Work.svelte'
  import { lang, tr } from './lang.svelte.js'
  import { harness, left, windowName, keys as keyNames } from './lib.js'
  import { flip } from 'svelte/animate'
  import { look } from './look.svelte.js'
  import { fold, move, pop } from './motion.js'
  import { get, store } from './store.svelte.js'

  let v = $derived(store.view)
  let adding = $state(false)
  let later = $state(false)
  let finding = $state(false)
  let keysShown = $state(false)
  let width = $state(1024)
  /** Too narrow for the sidebar beside the page: then it comes over it when asked for. */
  let tight = $derived(width < 54 * look.rem)
  let over = $state(false)
  let slim = $derived(tight ? !over : look.slim)
  const side = () => (tight ? (over = !over) : look.set('slim', !look.slim))
  $effect(() => {
    v.page
    v.chat
    tight
    over = false
  })
  let waiting = $derived(store.yours().length)
  let clis = $derived(Object.values(store.harness).filter((h) => h.installed && h.status !== 'disabled'))
  /**
   * The setup stays until the user leaves it, also when one of several assistants is ready. Right after a start they are still being checked.
   * It is for somebody new: who worked here before, or switched an assistant off, is told on the page instead of losing it.
   */
  $effect(() => {
    if (store.setup?.ready || store.lacks === 'off' || store.chats().length) later = true
    if (store.setup && !store.setup.ready && !later && !store.setup.pieces.some((p) => p.kind === 'cli' && p.state === 'checking')) store.first = true
  })

  $effect(() => {
    document.title = waiting ? `(${waiting}) Rolica` : 'Rolica'
  })
  /** What is on the screen has been read. */
  $effect(() => {
    const c = store.chat[v.chat]
    if (v.page === 'work' && c?.unread && !store.hidden) get('chat.edit', { chat: c.id, unread: false }).catch(() => {})
  })
  function keys(e) {
    if (!store.ready || store.first || store.denied) return
    const [k, ctrl] = [e.key.toLowerCase(), e.ctrlKey || e.metaKey]
    // What lies on top answers for itself.
    const free = !document.querySelector('dialog[open], [popover]:popover-open')
    if (ctrl && !e.altKey && k === 'k' && !e.shiftKey) (free || finding) && (finding = !finding)
    else if (!free) return
    else if (ctrl && !e.altKey && k === 'o' && e.shiftKey) store.begin(store.chat[v.page === 'work' ? v.chat : '']?.project)
    else if (ctrl && !e.altKey && k === 'b' && !e.shiftKey) side()
    else if (ctrl && !e.altKey && k === ',') store.go('settings')
    else if (ctrl && !e.altKey && k === '/') keysShown = true
    else if (e.altKey && !ctrl && (k === 'arrowdown' || k === 'arrowup')) store.step(k === 'arrowdown' ? 1 : -1)
    else if (k === 'escape' && over) over = false
    else if (k === 'escape' && v.page === 'work' && v.task) v.task = ''
    else return
    e.preventDefault()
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

<svelte:window onkeydown={keys} bind:innerWidth={null, (w) => (width = w)} />
{#key lang.code}
{#if store.denied}
  <div class="shut"><img src="/icon.svg" alt="" /><h1>{tr`Open Rolica from its icon`}</h1><p>{tr`This window is not allowed in yet. Close it, then press the Rolica icon in your list of apps, or type this in a terminal window:`} <code>rolica</code></p></div>
{:else if ['keep', 'delete'].includes(store.leaving)}
  <div class="shut"><img src="/icon.svg" alt="" /><h1>{tr`Rolica is off this computer`}</h1>
    <p>{store.leaving === 'keep' ? tr`Your data is kept. Install Rolica again at any time and go on where you left off.` : tr`Its data is deleted as well. Your projects and files are where they were.`}</p><p>{tr`You can close this window.`}</p></div>
{:else if store.ready && store.first}
  <Setup onlater={() => ((later = true), (store.first = false))} />
{:else if store.ready}
  <div class="app" class:slim class:tight style:--rail={look.wide('rail', '18rem')}>
    {#if over}<button class="veil" aria-label={tr`Close the sidebar`} onclick={() => (over = false)}></button>{/if}
    <div class="hold"><nav class="rail" aria-label={tr`Navigation`}>
      <div class="brand"><img src="/icon.svg" alt="" /><b class="grow">Rolica</b>
        <button class="btn small quiet square" onclick={side} aria-expanded={!slim} aria-label={slim ? tr`Show the sidebar` : tr`Make the sidebar small`} title={slim ? tr`Show the sidebar (Ctrl B)` : tr`Make the sidebar small (Ctrl B)`}><Icon name="side" size={18} /></button></div>
      <button class="to start" onclick={() => store.begin()} title={tr`New conversation (Ctrl Shift O)`}><Icon name="plus" size={18} /><span class="cut">{tr`New conversation`}</span></button>
      <button class="to" onclick={() => (finding = true)} title={tr`Search and commands (Ctrl K)`}><Icon name="search" size={18} /><span class="cut grow">{tr`Search`}</span><kbd>{keyNames('Ctrl K')}</kbd></button>
      <button class="to" class:on={v.page === 'home'} aria-current={v.page === 'home' ? 'page' : undefined} onclick={() => store.go('home')} title={tr`Home`}>
        <Icon name="home" size={18} /><span class="cut grow">{tr`Home`}</span>{#if waiting}<span class="badge num" title={tr`Waiting for you`}>{waiting}</span>{/if}
      </button>
      <button class="to" class:on={v.page === 'talks'} aria-current={v.page === 'talks' ? 'page' : undefined} onclick={() => store.search()} title={tr`All conversations`}><Icon name="chat" size={18} /><span class="cut">{tr`All conversations`}</span></button>
      <Rail onadd={() => (adding = true)} />
      <div class="pages">
        {#if store.stale}
          <button class="to news" onclick={() => store.reload()} title={tr`Rolica was updated. This window still shows the version from before; what is typed in open fields is lost when it loads anew.`}><Icon name="refresh" size={18} /><span class="cut">{tr`Show the new version`}</span></button>
        {:else if store.update?.update}
          <button class="to news" onclick={() => (store.asking = 'update')} title={tr`A new version of Rolica is there`}><Icon name="down" size={18} /><span class="cut">{tr`Update to ${store.update.newest}`}</span></button>
        {/if}
        {#each PAGES as [k, name, icon]}
          <button class="to" class:on={v.page === k} aria-current={v.page === k ? 'page' : undefined} onclick={() => store.go(k)} title={name}><Icon name={icon} size={18} /><span class="cut">{name}</span></button>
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
    </nav>{#if !slim && !tight}<Grip name="rail" min={13} max={34} label={tr`Width of the sidebar`} onfold={() => look.set('slim', true)} />{/if}</div>
    <main>
      {#key v.page}<div class="view">
        {#if v.page === 'home'}<Home onadd={() => (adding = true)} />
        {:else if v.page === 'work'}<Work />
        {:else if v.page === 'talks'}<Talks />
        {:else if v.page === 'team'}<Team />
        {:else if v.page === 'kit'}<Kit />
        {:else if v.page === 'accounts'}<Accounts />
        {:else}<Settings />{/if}
      </div>{/key}
    </main>
  </div>
  {#if v.review && store.mission[v.review]}<Result mission={store.mission[v.review]} onclose={() => (v.review = '')} />{/if}
  {#if adding}<Folder onclose={() => (adding = false)} />{/if}
  {#if finding}<Palette onclose={() => (finding = false)} onadd={() => (adding = true)} onkeys={() => (keysShown = true)} />{/if}
  {#if store.asking === 'update'}<Update onclose={() => (store.asking = '')} />
  {:else if store.asking === 'uninstall'}<Uninstall onclose={() => (store.asking = '')} />{/if}
  {#if keysShown}<Keys onclose={() => (keysShown = false)} />{/if}
{/if}

{#if !store.online && !store.denied && !['keep', 'delete'].includes(store.leaving)}
  <div class="lost" class:first={!store.ready || store.leaving} role="status">{store.leaving ? tr`Rolica is being updated and will be back in a moment…` : store.ready ? tr`Lost the connection to Rolica, connecting again…` : tr`Connecting to Rolica…`}</div>
{/if}
<div class="toasts" role="status">
  {#each store.toasts as t (t.id)}<button class:bad={t.bad} animate:flip={move} in:pop={{ y: 16 }} out:fold onclick={() => (store.toasts = store.toasts.filter((x) => x.id !== t.id))}><Icon name={t.bad ? 'warn' : 'check'} size={18} />{t.text}</button>{/each}
</div>
{/key}

<style>
  .app { height: 100%; display: grid; grid-template-columns: min(var(--rail), 45cqw) minmax(0, 1fr); transition: grid-template-columns 240ms var(--ease); }
  .app.slim, .app.tight { grid-template-columns: 3.7rem minmax(0, 1fr); }
  .hold { position: relative; min-width: 0; min-height: 0; }
  .rail { height: 100%; display: flex; flex-direction: column; overflow: hidden auto; padding: 0.6rem 0.6rem 0.5rem; background: var(--side); border-right: 1px solid var(--line); }
  .tight:not(.slim) .hold { z-index: 30; }
  .tight:not(.slim) .rail { width: min(var(--rail), 84cqw); box-shadow: var(--far); animation: out 220ms var(--ease); }
  @keyframes out { from { transform: translateX(-30%); opacity: 0; } }
  .veil { position: fixed; inset: 0; z-index: 29; background: light-dark(rgb(20 28 26 / 0.28), rgb(0 0 0 / 0.5)); animation: fade var(--mid); cursor: default; }
  .brand { display: flex; align-items: center; gap: 0.6rem; padding: 0.1rem 0.1rem 0.7rem 0.45rem; min-height: 2.9rem; }
  .brand img { width: 1.7rem; height: 1.7rem; }
  .brand b { font-size: 1.12rem; font-weight: 700; letter-spacing: -0.025em; }
  .rail > :global(:not(.list)) { flex: none; }
  .to { display: flex; align-items: center; gap: 0.7rem; width: 100%; min-height: 2.25rem; padding: 0 0.6rem; border-radius: 0.6rem; color: var(--soft); font-weight: 500; transition: background var(--fast), color var(--fast); }
  .to :global(svg) { transition: transform var(--mid) var(--ease); }
  .to:hover { background: var(--lift); color: var(--text); }
  .to:active :global(svg) { transform: scale(0.88); }
  .to.on { background: var(--lift); color: var(--text); font-weight: 600; }
  .start { color: var(--text); }
  .news { color: var(--text); font-weight: 600; }
  .news :global(svg) { background: var(--run); color: var(--panel); border-radius: 50%; padding: 0.12rem; }
  .start :global(svg) { background: var(--ink); color: var(--ink-text); border-radius: 50%; padding: 0.12rem; }
  .start:hover :global(svg) { transform: rotate(90deg); }
  kbd { font: 500 var(--tiny) var(--sans); color: var(--dim); opacity: 0; transition: opacity var(--fast); }
  .to:hover kbd, .to:focus-visible kbd { opacity: 1; }
  .badge { min-width: 1.4rem; height: 1.4rem; border-radius: 0.7rem; padding: 0 0.4rem; background: var(--you); color: var(--you-ink); font-size: var(--tiny); font-weight: 700; display: grid; place-items: center; flex: none; animation: pop 0.35s var(--ease); }
  @keyframes pop { from { transform: scale(0.3); } }
  .pages { border-top: 1px solid var(--line); padding-top: 0.4rem; }
  .quota { display: flex; flex-wrap: wrap; gap: 0.4rem; width: 100%; margin-top: 0.3rem; padding: 0.5rem 0.6rem; border-radius: 0.6rem; transition: background var(--fast); }
  .quota:hover { background: var(--lift); }
  .quota span { display: grid; gap: 0.22rem; width: 2rem; justify-items: center; }
  .quota b { font-size: var(--tiny); font-weight: 700; color: var(--c); line-height: 1; }
  .quota i { width: 100%; height: 0.25rem; border-radius: 0.2rem; background: var(--lift); overflow: hidden; }
  .quota u { display: block; height: 100%; border-radius: inherit; background: var(--c); transition: width 0.6s var(--ease); }
  .quota .out { opacity: 0.45; }
  main { min-width: 0; min-height: 0; }
  .view { height: 100%; animation: come 180ms var(--ease); }
  @keyframes come { from { opacity: 0; transform: translateY(0.3rem); } }
  .shut { height: 100%; display: grid; place-content: center; justify-items: center; gap: 0.9rem; text-align: center; padding: 2rem; }
  .shut img { width: 4rem; height: 4rem; }
  .shut h1 { font-size: 1.5rem; font-weight: 700; }
  .shut p { max-width: 30rem; color: var(--soft); }
  .lost { position: fixed; top: 0; left: 50%; transform: translateX(-50%); background: var(--bad); color: light-dark(#fff, #2b0c07); font-weight: 600; padding: 0.4rem 1.2rem; border-radius: 0 0 0.7rem 0.7rem; z-index: 60; }
  .lost.first { background: var(--lift); color: var(--text); animation: come 0.2s 1.5s backwards; }
  /* Never over the buttons that lead elsewhere. */
  .toasts { position: fixed; right: 1.4rem; bottom: 1.4rem; display: grid; gap: 0.5rem; z-index: 70; width: min(27rem, 80vw); justify-items: end; pointer-events: none; }
  .toasts button { pointer-events: auto; display: flex; gap: 0.7rem; align-items: center; background: var(--panel); border: 1px solid var(--line2); border-radius: 0.8rem; padding: 0.65rem 1rem; box-shadow: var(--far); overflow-wrap: anywhere; }
  .toasts button :global(svg) { color: var(--ok); }
  .toasts .bad :global(svg) { color: var(--bad); }
  .slim .brand { flex-direction: column; padding-inline: 0; }
  .slim .brand b, .slim .to .cut, .slim .to kbd, .slim .rail > :global(.list), .slim .quota { display: none; }
  .slim .pages { margin-top: auto; }
  .slim .to { justify-content: center; padding: 0; position: relative; min-height: 2.6rem; }
  .slim .badge { position: absolute; top: 0; right: 0; min-width: 1.25rem; height: 1.25rem; }
  .app:not(.slim) .cut { animation: fade 260ms; }
</style>
