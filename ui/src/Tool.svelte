<script>
  import Icon from './Icon.svelte'
  import Said from './Said.svelte'
  import Modal from './Modal.svelte'
  import Needs from './Needs.svelte'
  import Recipe from './Recipe.svelte'
  import Sure from './Sure.svelte'
  import { tr } from './lang.svelte.js'
  import { KIND, clock } from './lib.js'
  import { act, get, store } from './store.svelte.js'

  /** One thing in the store. */
  let { item: i, used, signed, onchange, onclose } = $props()
  let values = $state({})
  let tools = $state.raw(null)
  let only = $state([])
  let trying = $state('')
  let skill = $state.raw(null)
  let edit = $state(null)
  let write = $state('')
  let trial = $state('')
  let deciding = $state(false)
  const p = $derived(i.proof)
  const able = $derived(p ? Object.values(p.tools).reduce((a, b) => a + b, 0) : 0)
  async function check() {
    if (await act('store.check', { name: i.name, what: i.what })) onchange()
  }
  async function fix(no) {
    deciding = true
    const ok = await act('store.fix', { name: i.name, what: i.what, no })
    deciding = false
    if (ok) onchange()
  }

  $effect(() => {
    if (i.what === 'skill') get('skill.show', { name: i.name }).then((r) => (skill = r), () => {})
    only = [...i.tools]
  })
  async function save(e) {
    e.preventDefault()
    if (await act('store.set', { name: i.name, values: Object.entries(values).filter(([, v]) => v).map(([k, v]) => `${k}=${v}`) })) {
      values = {}
      store.toast(tr`Saved.`, false)
      onchange()
    }
  }
  const LIST = { mcp: 'mcps', skill: 'skills', plugin: 'plugins' }[i.what]
  async function give(name, on) {
    const had = store.role(name)?.[LIST] ?? []
    if (await act('role.save', { name, [LIST]: on ? [...had, i.name] : had.filter((x) => x !== i.name) })) onchange()
  }
  async function test(name) {
    trying = name
    const r = await act('store.try', { name })
    trying = ''
    if (!r) return
    tools = r
    trial = name
    if (!only.length) only = r.map((t) => t.name)
  }
  async function tune() {
    const all = tools && only.length === tools.length
    const args = { name: i.name }
    if (tools) args.tools = all ? [] : only
    if (write.trim()) args.write = write.split('\n').map((x) => x.trim()).filter(Boolean)
    if (await act('store.tune', args)) {
      store.toast(tr`The limits are saved.`, false)
      onchange()
    }
  }
  async function login(name) {
    const r = await act('store.login', { name })
    if (r) window.open(r.url, '_blank', 'noopener')
  }
  async function logout(name) {
    if (await act('store.logout', { name })) onchange()
  }
  let updating = $state(false)
  async function update() {
    updating = true
    const r = await act('store.update', { name: i.name, what: i.what })
    updating = false
    if (!r) return
    if (r[0]?.error) store.toast(r[0].error)
    else store.toast(r[0]?.updated ? tr`Updated.` : tr`It is up to date.`, false)
    onchange()
  }
  async function remove() {
    if (await act('store.remove', { name: i.name, what: i.what })) {
      onclose()
      onchange()
    }
  }
  async function keep(e) {
    e.preventDefault()
    if (await act('skill.save', edit)) {
      edit = null
      skill = await get('skill.show', { name: i.name })
      onchange()
    }
  }
</script>

<Modal title={i.title || i.name} {onclose} width="44rem">
  <Said text={i.about}>{#snippet show([t])}<p class="soft">{t}</p>{/snippet}</Said>
  <p class="hint">{KIND[i.what][0]} ({KIND[i.what][1]}){i.origin?.source && !i.origin.source.startsWith('{') ? tr` from ${i.origin.source}` : ''}{i.origin?.at ? tr`, installed ${clock(i.origin.at)}` : ''}{i.origin?.by === 'leader' ? tr`, written by the leader` : ''}</p>
  <div class="who"><Icon name="team" size={18} />
    {#each used as n (n)}<span class="chip">{store.role(n)?.title ?? n}<button aria-label={tr`Take away from ${store.role(n)?.title ?? n}`} title={tr`Take away`} onclick={() => give(n, false)}><Icon name="close" size={13} /></button></span>{:else}<span class="soft">{tr`Nobody has it yet.`}</span>{/each}
    <select class="field" value="" aria-label={tr`Give to`} onchange={(e) => (give(e.target.value, true), (e.target.value = ''))}><option value="">{tr`Give to…`}</option>{#each store.roles.filter((r) => !used.includes(r.name) && r.name !== 'leader') as r}<option value={r.name}>{r.title}</option>{/each}</select>
  </div>
  {#if i.holds.length}<p class="small soft">{tr`Contains: ${i.holds.join(', ')}`}</p>{/if}

  {#if p}
    <div class="state {p.stage}">
      {#if p.stage === 'checking'}<b><Icon name="refresh" size={17} />{tr`Being checked…`}</b>{#if p.why}<p>{p.why}</p>{/if}
      {:else if p.stage === 'works'}<b><Icon name="check" size={18} />{able ? tr`It works and can do ${able} {0:thing|things}` : tr`It is ready to use`}</b><p class="dim small">{tr`Checked ${clock(p.at)}. This shows that it runs, not that it is safe: only keep what you trust.`}</p>
      {:else if p.stage === 'fix'}<b><Icon name="warn" size={18} />{tr`It does not start yet. Repair it like this?`}</b>
        <p>{p.fix.why}</p>
        <div class="ba"><small>{tr`Now`}</small><code class="run">{p.fix.was}</code><small>{tr`After the repair`}</small><code class="run">{p.fix.now}{#each [...p.fix.env, ...p.fix.headers] as e}<br />{e}{/each}</code></div>
        {#if p.fix.needs.length}<p class="small">{tr`After that it asks you for: ${p.fix.needs.map((n) => n.name).join(', ')}`}</p>{/if}
        <p class="hint">{p.fix.by ? tr`Suggested by an AI (${p.fix.by}) from the error and the instructions. Nothing has been changed yet.` : tr`This is how it worked the last time. Nothing has been changed yet.`}</p>
        <div class="row wrap"><button class="btn main" disabled={deciding} onclick={() => fix(false)}>{tr`Repair and try again`}</button><button class="btn quiet" disabled={deciding} onclick={() => fix(true)}>{tr`No`}</button></div>
      {:else}<b><Icon name={p.stage === 'failed' ? 'warn' : 'key'} size={18} />{p.stage === 'failed' ? tr`It does not work, so nobody new gets it` : tr`One more step for you`}</b><p>{p.why}</p>{/if}
      {#each p.notes as n}<p class="small">{n}</p>{/each}
      {#if p.detail && p.stage !== 'checking'}<details><summary>{tr`What the program said`}</summary><pre>{p.detail}</pre></details>{/if}
      {#if p.stage !== 'checking' && p.stage !== 'fix'}<button class="btn small" onclick={check}><Icon name="refresh" size={15} />{tr`Check again`}</button>{/if}
    </div>
  {:else}<button class="btn left" onclick={check}><Icon name="play" size={16} />{tr`Check whether it works`}</button>{/if}
  {#if i.recipe}<Recipe recipe={i.recipe} onforget={onchange} />{/if}

  {#if i.needs.length}
    <form class="stack box" onsubmit={save}><b>{i.missing.length ? tr`Needs a key before it can be used` : tr`Keys and settings`}</b><Needs needs={i.needs} had={i.needs.map((n) => n.name).filter((n) => !i.missing.includes(n))} bind:values /><button class="btn {i.missing.length ? 'main' : ''}">{tr`Save`}</button></form>
  {/if}
  {#each i.servers as d (d.name)}
    <div class="row wrap">
      {#if i.what === 'plugin'}<span class="grow door"><b>{d.name.slice(i.name.length + 1)}</b><small>{d.runs}</small></span>{/if}
      <button class="btn" disabled={!!trying || i.missing.length} onclick={() => test(d.name)}><Icon name="play" size={16} />{trying === d.name ? tr`Trying…` : tr`Try it`}</button>
      {#if signed.includes(d.name)}<button class="btn" onclick={() => logout(d.name)}>{tr`Sign out`}</button><span class="ok"><Icon name="check" size={17} />{tr`Signed in`}</span>
      {:else if d.web && (!i.needs.length || i.what === 'plugin')}<button class="btn" onclick={() => login(d.name)}><Icon name="key" size={17} />{tr`Sign in`}</button>{/if}
    </div>
    {#if i.what === 'plugin' && tools && trial === d.name}
      <div class="box stack"><p><b>{tr`Works well.`}</b> {tr`It can do ${tools.length} {0:thing|things}.`}</p><div class="tools">{#each tools as t (t.name)}<span><code>{t.name}</code><small>{t.about}</small></span>{/each}</div></div>
    {/if}
  {/each}
  {#if i.what === 'mcp'}
    {#if tools}
      <div class="box stack"><p><b>{tr`Works well.`}</b> {tr`It can do ${tools.length} {0:thing|things}. Untick what the team should not use.`}</p>
        <div class="tools">{#each tools as t (t.name)}<label><input type="checkbox" checked={only.includes(t.name)} onchange={() => (only = only.includes(t.name) ? only.filter((x) => x !== t.name) : [...only, t.name])} /><span><code>{t.name}</code><small>{t.about}</small></span></label>{/each}</div>
      </div>
    {:else if i.tools.length}<p class="small soft">{tr`Only allow:`} <code>{i.tools.join(', ')}</code></p>{/if}
    <details><summary>{tr`Advanced`}</summary><div class="stack more">
      {#each i.runs as r}<code class="run">{r}</code>{/each}
      <label class="f">{tr`Folders it may change`}<small>{tr`One folder per line. Normally it cannot change anything outside the place of work.`}</small><textarea class="field mono" rows="2" bind:value={write}></textarea></label>
    </div></details>
    {#if tools || write.trim()}<button class="btn main left" onclick={tune}>{tr`Save limits`}</button>{/if}
  {:else if skill && !edit}
    <details open={i.origin?.by !== ''}><summary>{tr`Content`}</summary><Said text={skill.body} /></details>
  {/if}
  {#if edit}
    <form class="stack" onsubmit={keep}><label class="f">{tr`When to use it?`}<input class="field" bind:value={edit.about} /></label><label class="f">{tr`How to do it`}<textarea class="field mono" rows="14" bind:value={edit.body}></textarea></label><div class="row"><button class="btn main">{tr`Save`}</button><button type="button" class="btn quiet" onclick={() => (edit = null)}>{tr`Never mind`}</button></div></form>
  {/if}
  <div class="row wrap end">
    {#if skill?.own && !edit}<button class="btn" onclick={() => (edit = { name: i.name, about: skill.about ?? '', body: skill.body })}><Icon name="edit" size={17} />{tr`Edit`}</button>{/if}
    {#if i.origin?.at && i.origin.source !== tr`written in Rolica`}<button class="btn quiet" disabled={updating} onclick={update}><Icon name="refresh" size={17} />{updating ? tr`Updating…` : tr`Update`}</button>{/if}
    <Sure onsure={remove} ask={tr`Press again to remove`}><Icon name="trash" size={17} />{tr`Remove from the toolbox`}</Sure>
  </div>
</Modal>

<style>
  b { font-weight: 600; }
  .who { display: flex; flex-wrap: wrap; gap: 0.5rem 0.6rem; align-items: center; }
  .who select { width: auto; min-width: 9rem; }
  .chip { display: inline-flex; align-items: center; gap: 0.3rem; background: var(--lift); border-radius: 0.6rem; padding: 0.3rem 0.35rem 0.3rem 0.75rem; font-weight: 500; font-size: 0.94rem; }
  .chip button { padding: 0.3rem; border-radius: 0.4rem; color: var(--dim); }
  .chip button:hover { color: var(--bad); }
  .state { background: var(--raise); border-radius: 0.9rem; padding: 1rem; display: grid; gap: 0.6rem; min-width: 0; overflow-wrap: anywhere; }
  .state b { display: flex; gap: 0.5rem; align-items: center; }
  .state .btn { justify-self: start; }
  .state pre { white-space: pre-wrap; font-size: var(--tiny); color: var(--soft); max-height: 14rem; overflow: auto; margin: 0.4rem 0 0; }
  .state.works b { color: var(--ok); }
  .state.failed b { color: var(--bad); }
  .state.fix, .state.key, .state.login { background: var(--you-soft); }
  .state.checking b { color: var(--run); }
  .ba { display: grid; gap: 0.35rem; }
  .door { min-width: 12rem; overflow-wrap: anywhere; }
  .box { background: var(--raise); border-radius: 0.9rem; padding: 1rem; }
  .box .btn { justify-self: start; }
  .ok { display: flex; align-items: center; gap: 0.4rem; color: var(--ok); font-weight: 500; }
  .tools { display: grid; gap: 0.5rem; max-height: 20rem; overflow-y: auto; }
  .tools label { display: flex; gap: 0.7rem; align-items: start; cursor: pointer; }
  .tools input { width: 1.1rem; height: 1.1rem; margin-top: 0.25rem; accent-color: var(--run); flex: none; }
  small { display: block; color: var(--dim); font-size: var(--tiny); line-height: 1.4; }
  summary { cursor: pointer; font-weight: 500; }
  .more { padding-top: 0.8rem; }
  .run { background: var(--bg); padding: 0.5rem 0.7rem; border-radius: 0.5rem; overflow-wrap: anywhere; }
  .left { justify-self: start; }
  .end { border-top: 1px solid var(--line); padding-top: 1rem; }
</style>
