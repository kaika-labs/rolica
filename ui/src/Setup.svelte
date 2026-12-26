<script>
  import Icon from './Icon.svelte'
  import Tongue from './Tongue.svelte'
  import { tr } from './lang.svelte.js'
  import { harness, size } from './lib.js'
  import { act, get, store } from './store.svelte.js'

  let { onlater } = $props()
  let pieces = $derived(store.setup.pieces)
  let clis = $derived(pieces.filter((p) => p.kind === 'cli'))
  let picked = $state([])
  let started = $state(false)
  let opened = $state({})

  $effect(() => {
    const here = clis.filter((p) => p.state !== 'missing').map((p) => p.name)
    if (here.length && !picked.length && !started) picked = here
  })
  const working = (p) => ['wait', 'check', 'download', 'install'].includes(p.progress?.stage)
  let wanted = $derived(pieces.filter((p) => p.kind !== 'cli' || picked.includes(p.name)))
  let todo = $derived(wanted.filter((p) => p.state === 'missing' || p.state === 'blocked'))
  let busy = $derived(pieces.some(working))
  let failed = $derived(wanted.filter((p) => p.progress?.stage === 'failed'))
  let mine = $derived(clis.filter((p) => picked.includes(p.name)))
  /** 1 choose, 2 install, 3 sign in */
  let door = $derived(mine.some((p) => ['login', 'blocked', 'checking'].includes(p.state)))
  /** Nothing to sign in to and nothing to work with: the installation has to go on first. */
  let broken = $derived(!busy && started && failed.length > 0 && !store.setup.ready && !door)
  /** What went wrong, each cause once. */
  let causes = $derived(Object.entries(Object.groupBy(failed, (p) => p.progress.error)))
  let step = $derived(busy ? 2 : started && (!todo.some((p) => p.kind === 'cli' || p.name === 'git') || failed.length) ? 3 : started ? 2 : 1)

  async function install() {
    started = true
    if (todo.length) await act('setup.install', { names: todo.map((p) => p.name) })
  }
  const toggle = (n) => (picked = picked.includes(n) ? picked.filter((x) => x !== n) : [...picked, n])
  async function login(p) {
    opened[p.name] = !!(await act('setup.login', { name: p.name }))
  }
  const check = async () => {
    await act('cli.check')
    store.setup = await get('setup.status')
  }
  const share = (g) => (g.stage === 'done' ? 100 : g.stage === 'install' ? 96 : g.total ? (92 * g.done) / g.total : 4)
  const say = (p) => {
    const g = p.progress
    if (!g) return p.state === 'missing' ? tr`Not installed` : tr`Installed`
    if (g.stage === 'wait') return tr`Waiting for its turn`
    if (g.stage === 'check') return tr`Looking for a new version`
    if (g.stage === 'download') return g.total ? `${size(g.done)} / ${size(g.total)}` : tr`Fetching`
    return { install: tr`Installing`, done: tr`Done`, failed: g.error }[g.stage]
  }
  let at = $derived(broken ? 2 : step)
  const STEPS = [tr`Choose assistants`, tr`Install`, tr`Sign in`]
</script>

<div class="setup"><div class="in">
  <div class="tongue"><Tongue /></div>
  <header>
    <img src="/icon.svg" alt="" />
    <h1>{step === 1 ? tr`Welcome to Rolica` : step === 2 ? tr`Rolica is getting your computer ready` : broken ? tr`Not finished yet` : store.setup.ready && !door ? tr`Your team is ready` : tr`Last step: sign in`}</h1>
    <p>
      {step === 1 ? tr`Rolica is a team of AI assistants that works for you. It uses AI accounts you already have. Which of these do you have?`
      : step === 2 ? tr`Everything comes straight from its publisher and is checked before use. You can leave this window open and do something else.`
      : broken ? tr`Something could not be fetched. What is already installed is kept.`
      : store.setup.ready && !door ? tr`Just say what needs doing. You can always add more assistants on the page AI accounts.`
      : tr`Press Sign in, and a small window opens and takes you to the provider's page. Rolica never sees your password.`}
    </p>
    <ol>{#each STEPS as s, i}<li class:on={at === i + 1} class:past={at > i + 1}><b>{#if at > i + 1}<Icon name="check" size={14} />{:else}{i + 1}{/if}</b>{s}</li>{/each}</ol>
  </header>

  {#if step === 1}
    <div class="grid">
      {#each clis as p (p.name)}
        {@const h = harness(p.name)}
        {@const on = picked.includes(p.name)}
        <button class="card pick" class:on aria-pressed={on} onclick={() => toggle(p.name)}>
          <span class="mark" style:--c={h.color}>{h.mark}</span>
          <span class="grow"><b>{h.name}</b><small>{p.name === 'opencode' ? tr`No account yet? Try this one for free` : p.about}</small>
            {#if store.harness[p.name]?.max_access === 'read'}<small>{tr`Only reads and checks, so another assistant is needed to create files`}</small>{/if}
          </span>
          <i>{#if on}<Icon name="check" size={16} />{/if}</i>
        </button>
      {/each}
    </div>
    <footer><button class="btn quiet" onclick={onlater}>{tr`Later`}</button><button class="btn main big" disabled={!picked.length} onclick={install}>{todo.length ? tr`Install everything for me` : tr`Continue`}</button></footer>
  {:else if step === 2}
    <div class="card list">
      {#each wanted as p (p.name)}
        <div class="bar" class:bad={p.progress?.stage === 'failed'}>
          <span class="grow"><b>{p.title}</b><small>{tr`from ${p.from}`}</small></span>
          <span class="num">{say(p)}</span>
          <i><u class:live={working(p)} style:width="{p.progress ? share(p.progress) : p.state === 'missing' ? 0 : 100}%"></u></i>
        </div>
      {/each}
    </div>
  {:else}
    {#if failed.length}
      <div class="card list">
        {#each causes as [why, all] (why)}<p class="err"><Icon name="warn" size={18} /><span><b>{tr`${all.map((p) => p.title).join(', ')} could not be installed.`}</b> {why}</span></p>{/each}
        {#if !broken}<button class="btn" onclick={install}><Icon name="refresh" size={17} />{tr`Try again`}</button>{/if}
      </div>
    {/if}
    <div class="grid" class:one={mine.filter((p) => p.state !== 'missing').length === 1}>
      {#each mine.filter((p) => p.state !== 'missing') as p (p.name)}
        {@const h = harness(p.name)}
        <div class="card pick">
          <span class="mark" style:--c={h.color}>{h.mark}</span>
          <span class="grow"><b>{h.name}</b>
            <small>{p.state === 'ready' ? (p.sure || p.name === 'opencode' ? tr`Ready` : tr`Installed`) : p.state === 'checking' ? tr`Checking whether it is genuine` : p.state === 'blocked' ? p.detail : opened[p.name] ? tr`Follow the window that has just opened, then come back here` : tr`Use ${h.account}`}</small></span>
          {#if p.state === 'ready'}<span class="ok"><Icon name="check" size={22} /></span>
          {:else if p.state === 'login'}<button class="btn {opened[p.name] ? '' : 'main'}" onclick={() => login(p)}>{opened[p.name] ? tr`Open again` : tr`Sign in`}</button>{/if}
        </div>
      {/each}
    </div>
    <footer>
      <button class="btn quiet" onclick={() => (started = false)}>{tr`Back`}</button>
      {#if broken}<button class="btn main big" onclick={install}><Icon name="refresh" size={18} />{tr`Try again`}</button>
      {:else if store.setup.ready}<button class="btn main big" onclick={onlater}>{tr`Start using Rolica`}</button>
      {:else}<button class="btn big" onclick={check}><Icon name="refresh" size={18} />{tr`I have signed in`}</button>{/if}
    </footer>
  {/if}
</div></div>

<style>
  .setup { height: 100%; overflow-y: auto; }
  .in { max-width: 50rem; margin: 0 auto; min-height: 100%; padding: 3rem 1.5rem; display: grid; align-content: center; gap: 1.8rem; }
  .tongue { justify-self: end; }
  header { display: grid; justify-items: center; text-align: center; gap: 0.8rem; }
  h1 { font-size: clamp(1.6rem, 3vw, 2.2rem); font-weight: 700; letter-spacing: -0.02em; line-height: 1.25; }
  header img { width: 3.5rem; height: 3.5rem; }
  header p { max-width: 38rem; color: var(--soft); font-size: 1.05rem; }
  ol { list-style: none; display: flex; flex-wrap: wrap; justify-content: center; gap: 0.5rem 1.8rem; padding: 0; margin: 0.7rem 0 0; color: var(--dim); font-weight: 500; }
  li { display: flex; align-items: center; gap: 0.55rem; }
  li b { width: 1.65rem; height: 1.65rem; border-radius: 50%; display: grid; place-items: center; background: var(--lift); font-size: var(--tiny); }
  li.on { color: var(--text); }
  li.on b { background: var(--run); color: var(--bg); }
  li.past b { background: var(--ok-soft); color: var(--ok); }
  .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 0.8rem; }
  .grid.one { grid-template-columns: minmax(0, 28rem); justify-content: center; }
  .pick { display: flex; align-items: center; gap: 1rem; padding: 1.05rem 1.15rem; min-height: 5.6rem; transition: border-color 0.15s, background 0.15s; }
  button.pick:hover { border-color: var(--line2); }
  .pick.on { border-color: var(--run); background: var(--run-soft); }
  .mark { width: 2.7rem; height: 2.7rem; border-radius: 0.8rem; display: grid; place-items: center; font-weight: 700; font-size: 1.2rem; color: var(--c); background: color-mix(in srgb, var(--c) 14%, transparent); flex: none; }
  b { font-weight: 600; }
  .pick b, .bar b { display: block; }
  small { display: block; color: var(--dim); font-size: 0.89rem; line-height: 1.45; }
  .pick > i { width: 1.6rem; height: 1.6rem; border-radius: 0.5rem; border: 2px solid var(--line2); display: grid; place-items: center; flex: none; }
  .pick.on > i { background: var(--run); border-color: var(--run); color: var(--bg); }
  .ok { color: var(--ok); }
  footer { display: flex; justify-content: center; align-items: center; gap: 0.8rem; }
  .list { padding: 0.5rem 1.3rem; display: grid; }
  .bar { display: grid; grid-template-columns: 1fr auto; gap: 0.15rem 1rem; align-items: center; padding: 0.8rem 0; }
  .bar small { display: inline; }
  .bar b { display: inline; margin-right: 0.5rem; }
  .bar .num { font-size: 0.92rem; color: var(--soft); text-align: right; overflow-wrap: anywhere; }
  .bar.bad .num { color: var(--bad); }
  .bar i { grid-column: 1 / 3; height: 0.5rem; border-radius: 0.4rem; background: var(--lift); overflow: hidden; margin-top: 0.3rem; }
  .bar u { display: block; height: 100%; border-radius: inherit; background: var(--ok); transition: width 0.4s linear; position: relative; overflow: hidden; }
  .bar u.live { background: var(--run); }
  .bar u.live::after { content: ''; position: absolute; inset: 0; background: linear-gradient(90deg, transparent, rgb(255 255 255 / 0.45), transparent); animation: shine 1.5s infinite; }
  @keyframes shine { from { transform: translateX(-100%); } to { transform: translateX(100%); } }
  .err { display: flex; gap: 0.7rem; color: var(--bad); padding: 0.7rem 0; overflow-wrap: anywhere; }
  .list .btn { justify-self: start; margin-bottom: 0.7rem; }
  @container (max-width: 45rem) { .grid { grid-template-columns: 1fr; } }
</style>
