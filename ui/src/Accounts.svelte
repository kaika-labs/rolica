<script>
  import Icon from './Icon.svelte'
  import Picks from './Picks.svelte'
  import Sure from './Sure.svelte'
  import { tr } from './lang.svelte.js'
  import { clock, count, harness, left, purse, size, windowName } from './lib.js'
  import { act, store } from './store.svelte.js'

  let pieces = $derived(store.setup?.pieces ?? [])
  let clis = $derived(pieces.filter((p) => p.kind === 'cli').sort((a, b) => (b.state !== 'missing') - (a.state !== 'missing')))
  let tools = $derived(pieces.filter((p) => p.kind !== 'cli'))
  let off = $derived(Object.values(store.harness).filter((h) => h.status === 'disabled'))
  let checking = $state(false)
  /** Whose ways to sign in are shown. */
  let asked = $state('')
  const working = (p) => ['wait', 'check', 'download', 'install'].includes(p.progress?.stage)
  const say = (g) => (g.stage === 'download' && g.total ? tr`Fetching ${Math.round((100 * g.done) / g.total)}% of ${size(g.total)}` : { wait: tr`Waiting for its turn`, check: tr`Looking for a new version`, download: tr`Fetching`, install: tr`Installing` }[g.stage])
  const install = (n) => act('setup.install', { names: [n] })
  async function check() {
    checking = true
    await act('cli.check')
    await store.look()
    checking = false
  }
  const tone = (n) => (n > 40 ? 'var(--ok)' : n > 12 ? 'var(--you)' : 'var(--bad)')
  const set = (n, k, v) => act('settings.set', { key: `harness.${n}.${k}`, value: v })
</script>

{#snippet sign(p, text, cls)}
  {#if p.ways?.length > 1}
    <span class="ways"><button class={cls} aria-expanded={asked === p.name + cls} onclick={() => (asked = asked === p.name + cls ? '' : p.name + cls)}>{text}</button>
      {#if asked === p.name + cls}<span class="card menu">{#each p.ways as w (w.key)}<button onclick={() => ((asked = ''), act('setup.login', { name: p.name, way: w.key }))}>{w.title}</button>{/each}</span>{/if}</span>
  {:else}<button class={cls} onclick={() => act('setup.login', { name: p.name })}>{text}</button>{/if}
{/snippet}

<div class="page"><div>
  <div class="row name"><h1 class="grow">{tr`AI accounts`}</h1><button class="btn" disabled={checking} onclick={check}><Icon name="refresh" size={17} />{checking ? tr`Checking…` : tr`Check now`}</button></div>
  <p class="lead">{tr`The team works with these very accounts. When one has no turns left, its unfinished work goes to somebody in the same role on another account. You sign in inside each maker's own program, and Rolica never sees a password. The logins that Rolica keeps are encrypted.`}</p>

  {#each clis as p (p.name)}
    {@const h = store.harness[p.name]}
    {@const x = harness(p.name)}
    {@const used = store.meta.tokens?.[p.name]}
    <section class="card" class:gone={p.state === 'missing'}>
      <div class="top">
        <span class="mark" style:--c={x.color}>{x.mark}</span>
        <div class="grow"><h2>{x.name}</h2>
          <small>
            {#if working(p)}{say(p.progress)}
            {:else if p.progress?.stage === 'failed'}<span style:color="var(--bad)">{tr`Not installed: ${p.progress.error}`}</span>
            {:else if p.state === 'missing'}{p.about}
            {:else}{tr`Version ${p.version}${p.origin === 'official' ? tr`, genuine from ${p.from}` : p.origin === 'checking' ? tr`, checking where it comes from` : ''}`}{/if}
          </small></div>
        {#if p.update && !working(p) && ['ready', 'login'].includes(p.state)}<button class="btn small" onclick={() => install(p.name)}><Icon name="save" size={16} />{tr`Update to ${p.newest}`}</button>{/if}
        {#if working(p)}<i class="spin"></i>
        {:else if p.state === 'missing'}<button class="btn main" onclick={() => install(p.name)}>{tr`Install`}</button>
        {:else if p.state === 'login'}{@render sign(p, tr`Sign in`, 'btn main')}
        {:else if p.state === 'blocked'}<button class="btn main" onclick={() => install(p.name)}>{tr`Install the genuine version`}</button>
        {:else if h?.status === 'limited'}<span class="state you">{tr`No turns left for now`}</span>
        {:else}<span class="state ok"><Icon name="check" size={18} />{h?.on_request ? tr`Kept back` : tr`Ready`}</span>{/if}
      </div>
      {#if p.state === 'blocked' || (p.state === 'login' && p.name === 'agy')}<p class="say">{p.detail}</p>{/if}
      {#if h?.status === 'limited'}<div class="say row"><span class="grow">{h.until ? tr`Can be used again from ${clock(h.until)}.` : ''}{#if h.detail}<details><summary>{tr`What the maker answered`}</summary><small>{h.detail}</small></details>{/if}</span><button class="btn small" onclick={() => act('cli.retry', { name: p.name })}>{tr`Try again now`}</button></div>{/if}
      {#if h && p.state !== 'missing'}
        {#if p.state === 'ready' && h.account}<p class="who"><span class="grow">{h.account}</span>{#if p.name === 'opencode' && h.kept === 'system'}{@render sign(p, tr`Sign in`, 'btn small')}{/if}</p>{/if}
        {#each h.empty.filter((e) => new Date(e.until) > Date.now()) as e (e.purse)}<div class="say row"><span class="grow">{tr`${purse(e.purse)}: no turns left until ${clock(e.until)}. The other models go on working.`}<details><summary>{tr`What the maker answered`}</summary><small>{e.detail}</small></details></span><button class="btn small" onclick={() => act('cli.retry', { name: p.name })}>{tr`Try again now`}</button></div>{/each}
        {#if h.windows.length}
          <div class="wins">
            {#each h.windows as w}
              {@const n = left(w)}
              <div><span class="row"><b class="grow">{windowName(w.name)}</b><span class="num">{tr`left`} <b>{n}%</b></span></span><i class="bar"><u style:width="{n}%" style:background={tone(n)}></u></i>{#if w.resets}<small>{tr`full again at ${clock(w.resets)}`}</small>{/if}</div>
            {/each}
          </div>
        {:else if p.state === 'ready' && h.per_use}<p class="small dim">{tr`This account pays for each use, so there is no number of turns to show. When the balance is used up, the work goes to another assistant.`}</p>
        {:else if p.state === 'ready'}<p class="small dim">{tr`This maker does not tell how many turns are left. Rolica notices by itself when they run out.`}</p>{/if}
        {#if p.state !== 'login' && h.kept === 'rolica'}<p class="kept"><Icon name="lock" size={16} />{tr`Rolica keeps this login encrypted`}</p>
        {:else if p.state !== 'login' && h.kept === 'file'}<div class="kept open"><Icon name="lock" size={16} /><span class="grow">{tr`${x.name} keeps this login in a file by itself, not encrypted. Sign in once more here, and the team uses a login that Rolica keeps encrypted.`}</span>{@render sign(p, tr`Sign in`, 'btn small')}</div>{/if}
        <details class="more">
          <summary>{used?.week ? tr`The team used ${count(used.week)} tokens in 7 days` : tr`Details`}{#if h.picks.some((r) => r.standing === 'gone')}<span class="lost">{tr`A model you chose is not offered any more`}</span>{/if}</summary>
          <div class="opts">
            {#if used}<p class="small soft">{tr`Last 5 hours ${count(used.five_hours)}, today ${count(used.day)}, 7 days ${count(used.week)} tokens in ${used.runs} turns of work.`}</p>{/if}
            {#if h.measured}<p class="small dim">{tr`Last asked the maker at ${clock(h.measured)}`}</p>{/if}
            <div class="all"><Picks {h} /></div>
            <label class="switch"><input type="checkbox" checked={store.setting(`harness.${p.name}.on_request`)} onchange={(e) => set(p.name, 'on_request', e.target.checked)} /><span>{tr`Keep this account back`}<br /><small class="hint">{tr`Only for work that names ${x.name} in the plan, never as a stand-in for another account. Good for an account with few turns.`}</small></span></label>
            <label class="f">{tr`People who may use it at the same time`}<input class="field" type="number" min="1" max="32" value={store.setting(`harness.${p.name}.max_parallel`)} onchange={(e) => +e.target.value && set(p.name, 'max_parallel', +e.target.value)} /></label>
            <div class="row wrap">{#if p.newest && !p.update}<span class="new"><Icon name="check" size={16} />{tr`This is the newest version`}</span>{:else}<button class="btn small" disabled={working(p)} onclick={() => install(p.name)}><Icon name="refresh" size={16} />{tr`Look for a new version and install it`}</button>{/if}{@render sign(p, tr`Change account`, 'btn small quiet')}{#if h.kept === 'rolica'}<Sure cls="btn small quiet" ask={tr`Press again to sign out`} onsure={() => act('cli.forget', { name: p.name })}>{tr`Sign out`}</Sure>{/if}<button class="btn small quiet" onclick={() => set(p.name, 'enabled', false)}>{tr`Do not use for now`}</button></div>
          </div>
        </details>
      {/if}
    </section>
  {/each}
  {#each off as h (h.name)}<section class="card top gone"><span class="mark" style:--c={harness(h.name).color}>{harness(h.name).mark}</span><h2 class="grow">{harness(h.name).name}</h2><button class="btn" onclick={() => set(h.name, 'enabled', true)}>{tr`Use again`}</button></section>{/each}

  <h2 class="sec">{tr`Other things Rolica needs on this computer`}</h2>
  <div class="card list">
    {#each tools as p (p.name)}
      <div class="top"><span class="grow"><b>{p.title}</b><small>{working(p) ? say(p.progress) : p.progress?.stage === 'failed' ? p.progress.error : p.about}</small></span>
        {#if working(p)}<i class="spin"></i>{:else if p.state === 'missing'}<button class="btn small {p.name === 'git' ? 'main' : ''}" onclick={() => install(p.name)}>{tr`Install`}</button>{:else}<span class="state ok"><Icon name="check" size={17} />{p.version}</span>{/if}</div>
    {/each}
  </div>
</div></div>

<style>
  .new { display: inline-flex; align-items: center; gap: 0.4rem; color: var(--ok); font-weight: 500; margin-right: 0.4rem; }
  .lead { color: var(--soft); max-width: 46rem; margin: 0.4rem 0 1.5rem; }
  section { padding: 1.1rem 1.3rem; margin-bottom: 0.8rem; display: grid; grid-template-columns: minmax(0, 1fr); gap: 0.9rem; }
  section.gone { background: none; }
  .top { display: flex; align-items: center; gap: 1rem; }
  section.top { display: flex; }
  .page h2 { margin: 0; font-size: 1.12rem; }
  .page h2.sec { margin: 2.2rem 0 0.7rem; }
  .mark { width: 2.8rem; height: 2.8rem; border-radius: 0.85rem; display: grid; place-items: center; font-weight: 700; font-size: 1.2rem; color: var(--c); background: color-mix(in srgb, var(--c) 14%, transparent); flex: none; }
  small { display: block; color: var(--dim); font-size: 0.89rem; overflow-wrap: anywhere; }
  b { font-weight: 600; }
  .state { display: flex; align-items: center; gap: 0.45rem; font-weight: 600; font-size: 0.95rem; flex: none; }
  .ok { color: var(--ok); }
  .you { color: var(--you-text); }
  .say { background: var(--you-soft); padding: 0.7rem 0.95rem; border-radius: 0.7rem; font-size: 0.95rem; }
  .kept { display: flex; align-items: center; gap: 0.6rem; margin: 0; font-size: 0.93rem; color: var(--soft); flex-wrap: wrap; }
  .kept .grow { flex-basis: min(14rem, 100%); }
  .kept :global(svg) { color: var(--ok); }
  .kept.open :global(svg) { color: var(--you); }
  .who { display: flex; align-items: center; gap: 0.6rem; margin: 0; flex-wrap: wrap; }
  .ways { display: grid; gap: 0.4rem; justify-items: start; min-width: 0; }
  .ways:has(.menu) { flex: 1 1 100%; }
  .top:has(.menu) { flex-wrap: wrap; }
  .menu { display: grid; padding: 0.3rem; }
  .menu button { text-align: start; padding: 0.55rem 0.8rem; border-radius: 0.5rem; font-size: 0.95rem; min-height: 2rem; }
  .menu button:hover { background: var(--lift); }
  .wins { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(14rem, 100%), 1fr)); gap: 0.9rem 1.6rem; }
  .bar { display: block; height: 0.6rem; border-radius: 0.4rem; background: var(--lift); overflow: hidden; margin: 0.35rem 0 0.25rem; }
  .bar u { display: block; height: 100%; border-radius: inherit; transition: width 0.7s var(--ease); }
  summary { padding: 0.4rem 0; cursor: pointer; color: var(--soft); font-size: 0.93rem; }
  .lost { color: var(--you-text); font-weight: 500; margin-left: 0.8rem; }
  .opts { display: grid; grid-template-columns: 1fr 1fr; gap: 0.9rem; padding-top: 0.9rem; align-items: end; }
  .opts > p, .opts > .row, .opts > .all { grid-column: 1 / 3; }
  .list { padding: 0.3rem 1.3rem; }
  .list .top { padding: 0.75rem 0; border-top: 1px solid var(--line); }
  .list .top:first-child { border-top: 0; }
  .spin { width: 1.5rem; height: 1.5rem; border-radius: 50%; border: 3px solid var(--run-soft); border-top-color: var(--run); animation: turn 0.9s linear infinite; }
  @keyframes turn { to { transform: rotate(1turn); } }
  @container (max-width: 40rem) { .top { flex-wrap: wrap; } .top .grow { flex-basis: 9rem; } .name { flex-wrap: wrap; } .name h1 { flex-basis: 12rem; } .opts { grid-template-columns: 1fr; } .opts > * { grid-column: 1 !important; } }
</style>
