<script>
  import Hooks from './Hooks.svelte'
  import Icon from './Icon.svelte'
  import Sure from './Sure.svelte'
  import Tongue from './Tongue.svelte'
  import { tr } from './lang.svelte.js'
  import { family, look } from './look.svelte.js'
  import { act, get, store } from './store.svelte.js'

  let rules = $state('')
  let had = $state('')
  let health = $state.raw(null)
  let busy = $state('')
  let fonts = $state.raw([])
  get('settings.fonts').then((r) => (fonts = r.fonts), () => {})
  const FONTS = [['standard', tr`Standard`], ['system', tr`As the computer`], ['serif', tr`With serifs, like a book`], ['mono', tr`All letters equally wide`]]
  let size = $derived(look.size)
  /** Seen at once while dragging, kept when let go. */
  const grow = (n) => look.show(n, look.font)
  const keep = (key, value) => act('settings.set', { key, value }).then((ok) => ok || look.load())
  let ask = $state(window.Notification?.permission ?? 'denied')
  get('rules.show').then((r) => (rules = had = r.text), () => {})

  // The accounts have a page of their own, and `notify` a switch above.
  // Most machines can hold the team back; only where they cannot is this a question.
  const SCREEN = ['language', 'text_size', 'font', 'auto_translate', 'notify']
  const FIRST = [...(store.meta.sandboxed ? [] : ['allow_unsandboxed']), 'max_agents', 'archive_when_taken', 'archive_after_days', 'learn_roles', 'quota_reserve_percent', 'official_only', 'home_folder']
  let main = $derived(FIRST.map((k) => store.settings.find((s) => s.key === k)).filter(Boolean))
  let rest = $derived(store.settings.filter((s) => !FIRST.includes(s.key) && !SCREEN.includes(s.key) && !s.key.startsWith('harness.')).sort((a, b) => !a.about - !b.about))
  const set = (s, v) => act('settings.set', { key: s.key, value: v }).then((r) => r?.restart && store.toast(tr`This takes effect when Rolica is opened again.`, false))
  const lines = (v) => v.split('\n').map((x) => x.trim()).filter(Boolean)
  async function save() {
    if (await act('rules.set', { text: rules })) {
      had = rules
      store.toast(tr`Saved. The team follows it from the next task on.`, false)
    }
  }
  async function doctor() {
    busy = 'doctor'
    health = (await act('doctor.run')) || null
    busy = ''
  }
  async function backup() {
    const r = await act('backup.now')
    if (r) store.toast(tr`Backed up to ${r.path}`, false)
  }
  let looking = $state(false)
  let known = $state(false)
  async function news() {
    looking = true
    const u = await store.news(true)
    known = !u.error
    looking = false
  }
  async function quit() {
    await fetch('/api/shutdown', { method: 'POST' }).catch(() => {})
    store.toast(tr`Rolica is off. Open it again from its icon.`, false)
  }
</script>

{#snippet one(s)}
  {#if typeof s.value === 'boolean'}<label class="switch"><input type="checkbox" checked={s.value} onchange={(e) => set(s, e.target.checked)} /><span>{s.about ?? s.key}</span></label>
  {:else}<label class="f line"><span>{s.about ?? s.key}</span>
    {#if typeof s.value === 'number'}<input class="field num" type="number" value={s.value} onchange={(e) => e.target.value !== '' && set(s, +e.target.value)} />
    {:else if Array.isArray(s.value)}<textarea class="field mono" rows={Math.max(2, s.value.length)} value={s.value.join('\n')} onchange={(e) => set(s, lines(e.target.value))}></textarea>
    {:else}<input class="field" value={typeof s.value === 'string' ? s.value : JSON.stringify(s.value)} onchange={(e) => set(s, e.target.value)} />{/if}</label>{/if}
{/snippet}

<div class="page"><div>
  <h1>{tr`Settings`}</h1>

  <h2>{tr`Display`}</h2>
  <div class="card set">
    <div class="pick"><span>{tr`Language`}</span><Tongue /></div>
    <label class="switch"><input type="checkbox" checked={!!store.setting('auto_translate')} onchange={(e) => keep('auto_translate', e.target.checked)} /><span>{tr`Translate what the team writes`}<br /><small class="hint">{tr`The team works in English, which costs the fewest turns. Reports and notes are then shown in your language by themselves; otherwise press the translate icon beside them.`}</small></span></label>
    <div class="pick"><span>{tr`Text size`}</span>
      <span class="size"><button class="btn small" aria-label={tr`Smaller`} disabled={size <= 70} onclick={() => keep('text_size', Math.max(70, size - 10))}><small>A</small></button>
        <input type="range" min="70" max="250" step="5" value={size} aria-label={tr`Text size`} oninput={(e) => grow(+e.target.value)} onchange={(e) => keep('text_size', +e.target.value)} />
        <button class="btn small" aria-label={tr`Larger`} disabled={size >= 250} onclick={() => keep('text_size', Math.min(250, size + 10))}><big>A</big></button><b class="num">{size}%</b></span></div>
    <label class="pick"><span>{tr`Font`}</span>
      <select class="field font" value={look.font} style:font-family={family(look.font)} onchange={(e) => (look.show(look.size, e.target.value), keep('font', e.target.value))}>
        {#each FONTS as [k, n]}<option value={k} style:font-family={family(k)}>{n}</option>{/each}
        <optgroup label={tr`On this computer`}>{#each fonts.includes(look.font) || FONTS.some(([k]) => k === look.font) ? fonts : [look.font, ...fonts] as f}<option style:font-family={family(f)}>{f}</option>{/each}</optgroup>
      </select></label>
    <div class="pick"><span>{tr`Background`}</span><div role="group">{#each [['auto', tr`As the computer`], ['light', tr`Light`], ['dark', tr`Dark`]] as [k, n]}<button class:on={look.theme === k} aria-pressed={look.theme === k} onclick={() => look.set('theme', k)}>{n}</button>{/each}</div></div>
    <label class="switch"><input type="checkbox" checked={store.setting('notify')} onchange={async (e) => { act('settings.set', { key: 'notify', value: e.target.checked }); if (e.target.checked && ask === 'default') ask = await Notification.requestPermission() }} /><span>{tr`Show a notification when something needs you`}</span></label>
  </div>

  <h2>{tr`Rules for the whole team`}</h2>
  <p class="hint">{tr`Everybody reads them before they start. For example: always be polite, deliver files in Word format.`}</p>
  <textarea class="field rules" rows="5" bind:value={rules} aria-label={tr`Rules`}></textarea>
  <button class="btn main" disabled={rules === had} onclick={save}>{tr`Save rules`}</button>

  <h2>{tr`How the team works`}</h2>
  <div class="card set">{#each main as s (s.key)}{@render one(s)}{/each}
    {#if rest.length}<details><summary>{tr`Advanced settings`}</summary><div class="set in">{#each rest as s (s.key)}{@render one(s)}{/each}</div></details>{/if}
  </div>

  <Hooks />

  <h2>{tr`Computer and data`}</h2>
  <div class="card set">
    <div class="row wrap">
      <button class="btn" disabled={busy === 'doctor'} onclick={doctor}><Icon name="check" size={17} />{busy === 'doctor' ? tr`Checking…` : tr`Check this computer`}</button>
      <button class="btn" onclick={backup}><Icon name="save" size={17} />{tr`Back up now`}</button>
      <Sure onsure={quit} ask={tr`Press again to switch off`}>{tr`Switch Rolica off`}</Sure>
    </div>
    {#if health}<ul>{#each health as h}<li><span style:color={h.ok ? 'var(--ok)' : 'var(--bad)'}><Icon name={h.ok ? 'check' : 'warn'} size={18} /></span><b>{h.name}</b><span class="soft">{h.text}</span></li>{/each}</ul>{/if}
    <div class="pick"><span>{tr`Version ${store.meta.version}`}{#if store.update?.error}<br /><small class="hint" role="status">{store.update.error}</small>{:else if known && !store.update?.update}<br /><small class="hint" role="status">{tr`This is the newest version.`}</small>{/if}</span>
      <span class="row wrap">
        {#if store.update?.update}<button class="btn main" onclick={() => (store.asking = 'update')}><Icon name="down" size={17} />{tr`Update to ${store.update.newest}`}</button>
        {:else if known && !store.update?.error}<button class="btn quiet" onclick={() => (store.asking = 'update')}>{tr`Install again`}</button>{/if}
        {#if !store.update?.update}<button class="btn" disabled={looking} onclick={news}><Icon name="refresh" size={17} />{looking ? tr`Looking…` : tr`Look for updates`}</button>{/if}
      </span></div>
    <div class="pick"><span>{tr`Uninstall Rolica`}<br /><small class="hint">{tr`You choose whether your data stays.`}</small></span><button class="btn quiet danger" onclick={() => (store.asking = 'uninstall')}><Icon name="trash" size={17} />{tr`Uninstall…`}</button></div>
    <p class="hint">{tr`Rolica ${store.meta.version}. Everything here can be done in a terminal window as well; type`} <code>rolica --help</code>.</p>
  </div>
</div></div>

<style>
  .set { padding: 1.1rem 1.3rem; display: grid; grid-template-columns: minmax(0, 1fr); gap: 1.1rem; }
  .set.in { padding: 0.9rem 0 0; }
  .pick { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 1rem; font-weight: 500; }
  .pick > * { max-width: 100%; }
  .pick div { display: flex; flex-wrap: wrap; border: 1px solid var(--line2); border-radius: 0.7rem; overflow: hidden; }
  .pick .size { display: flex; flex-wrap: wrap; align-items: center; gap: 0.7rem; border: 0; }
  .size input { width: clamp(8rem, 22vw, 16rem); height: 2.4rem; accent-color: var(--run); }
  .size b { min-width: 3.2rem; text-align: right; }
  .size .btn { min-width: 2.6rem; justify-content: center; }
  .font { width: min(100%, 20rem); }
  .pick div button { white-space: nowrap; padding: 0.45rem clamp(0.7rem, 2vw, 1.1rem); font-weight: 500; color: var(--soft); }
  .pick .on { background: var(--lift); color: var(--text); font-weight: 600; }
  .line { grid-template-columns: 1fr 15rem; align-items: center; gap: 1.2rem; font-weight: 500; overflow-wrap: anywhere; }
  .rules { margin: 0.6rem 0; }
  summary { padding: 0.4rem 0; cursor: pointer; color: var(--soft); font-weight: 500; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 0.55rem; }
  li { display: grid; grid-template-columns: 1.2rem 10rem 1fr; gap: 0.8rem; align-items: start; overflow-wrap: anywhere; }
  li span:first-child { padding-top: 0.15rem; }
  b { font-weight: 600; }
  @container (max-width: 45rem) { .line { grid-template-columns: 1fr; gap: 0.3rem; } li { grid-template-columns: 1.2rem 1fr; } li .soft { grid-column: 2; } }
</style>
