<script>
  import Icon from './Icon.svelte'
  import Modal from './Modal.svelte'
  import Sure from './Sure.svelte'
  import { tr } from './lang.svelte.js'
  import { act, get, store } from './store.svelte.js'

  let hooks = $state.raw([])
  let events = $state.raw([])
  let form = $state(null)
  /** The name of the one that is being changed. */
  let was = $state('')
  let does = $state('text')
  let result = $state.raw(null)
  const load = () => get('hook.list').then((r) => ((hooks = r.hooks), (events = r.events)), (e) => store.toast(e.message))
  load()
  const about = (on) => ((t) => t.charAt(0).toUpperCase() + t.slice(1))(events.find((e) => e.name === on)?.about ?? on)
  const what = (h) => (h.text ? tr`Remind: “${h.text}”` : h.url ? tr`Tell ${h.url}` : tr`Run ${h.run}`)
  function edit(h) {
    form = { on: 'mission.review', name: '', run: '', url: '', text: '', tool: '', role: '', project: '', cli: '', timeout: 30, off: false, ...h }
    does = h?.run ? 'run' : h?.url ? 'url' : h?.text ? 'text' : 'run'
    was = h?.name ?? ''
    result = null
  }
  async function save(e) {
    e.preventDefault()
    const h = { ...form }
    for (const k of ['run', 'url', 'text']) if (k !== does) h[k] = ''
    const taken = (n) => n !== was && hooks.some((x) => x.name === n)
    h.name = h.name.trim()
    if (!h.name) for (let i = 1; !h.name || taken(h.name); i++) h.name = i > 1 ? `${about(h.on)} (${i})` : about(h.on)
    if (taken(h.name)) return store.toast(tr`There is already one called “${h.name}”. Please choose another name.`)
    if (await act('hook.save', h)) {
      // They are known by their names, so one with a new name would stand beside the old one.
      if (was && was !== h.name) await act('hook.remove', { name: was })
      form = null
      load()
    }
  }
  const flip = async (h) => (await act('hook.save', { ...h, off: !h.off })) && load()
  const test = async (h) => (result = { name: h.name, ...(await act('hook.test', { name: h.name })) })
  let refuse = $derived(events.find((e) => e.name === form?.on)?.may_refuse)
</script>

<div class="row h"><h2 class="grow">{tr`Automatic actions`}</h2><button class="btn small" onclick={() => edit()}><Icon name="plus" size={16} />{tr`Add`}</button></div>
<p class="hint">{tr`When something happens, Rolica does what you asked for by itself: tell another app, run a command, or remind somebody in the team.`}</p>
{#if hooks.length}
  <div class="card list">
    {#each hooks as h (h.name)}
      <div class="one" class:off={h.off}>
        <Icon name="bolt" size={20} /><span class="grow"><b>{h.name}</b><small>{about(h.on)}. {what(h)}</small>
          {#if result?.name === h.name && 'code' in result}<small class="out">{result.code === 0 ? tr`Works well` : result.code === 2 ? tr`Refused` : tr`Error ${result.code}`}{result.out || result.err ? `: ${result.out || result.err}` : ''}</small>{/if}</span>
        <button class="btn small quiet" onclick={() => test(h)}>{tr`Try`}</button><button class="btn small quiet" onclick={() => edit(h)}>{tr`Edit`}</button><button class="btn small quiet" onclick={() => flip(h)}>{h.off ? tr`Switch on` : tr`Switch off`}</button>
        <Sure cls="btn small quiet danger" ask={tr`Delete?`} onsure={async () => (await act('hook.remove', { name: h.name })) && load()}>{tr`Delete`}</Sure>
      </div>
    {/each}
  </div>
{/if}

{#if form}
  <Modal title={tr`Automatic actions`} onclose={() => (form = null)} width="40rem">
    <form class="stack" onsubmit={save}>
      <label class="f">{tr`When?`}<select class="field" bind:value={form.on}>{#each events as e}<option value={e.name}>{about(e.name)}</option>{/each}</select></label>
      <label class="f">{tr`Do what?`}<select class="field" bind:value={does}><option value="run">{tr`Run a command on this computer`}</option><option value="url">{tr`Tell a web address`}</option><option value="text">{tr`Remind the person at work`}</option></select></label>
      {#if does === 'run'}<label class="f">{tr`Command`}<small>{tr`The command gets the details as JSON.${refuse ? tr` Ending with code 2 means no.` : ''}`}</small><textarea class="field mono" rows="2" required bind:value={form.run}></textarea></label>
      {:else if does === 'url'}<label class="f">{tr`Address`}<input class="field" type="url" required bind:value={form.url} placeholder="https://" /></label>
      {:else}<label class="f">{tr`Reminder`}<textarea class="field" rows="3" required bind:value={form.text}></textarea></label>{/if}
      <details open={!!(form.role || form.project || form.cli || form.tool)}><summary>{tr`Only in some cases`}</summary><div class="two">
        <label class="f">{tr`Person`}<select class="field" bind:value={form.role}><option value="">{tr`Anybody`}</option>{#each store.roles as r}<option value={r.name}>{r.title}</option>{/each}</select></label>
        <label class="f">{tr`Project`}<select class="field" bind:value={form.project}><option value="">{tr`Anywhere`}</option>{#each store.projects as p}<option value={p.id}>{p.kind === 'desk' ? tr`General work` : p.name}</option>{/each}</select></label>
        <label class="f">AI<select class="field" bind:value={form.cli}><option value="">{tr`Any AI`}</option>{#each Object.keys(store.harness) as c}<option>{c}</option>{/each}</select></label>
        {#if form.on.startsWith('tool.')}<label class="f">{tr`Tool`}<input class="field mono" bind:value={form.tool} placeholder="shell(rm *)" /></label>{/if}
        <label class="f">{tr`Wait at most (seconds)`}<input class="field" type="number" min="1" bind:value={form.timeout} /></label>
      </div></details>
      <label class="f">{tr`A name to remember it by`}<input class="field" bind:value={form.name} placeholder={tr`Optional`} /></label>
      <button class="btn main big">{tr`Save`}</button>
    </form>
  </Modal>
{/if}

<style>
  .h { margin-top: 2.2rem; }
  .h h2 { margin: 0 !important; }
  .list { padding: 0.3rem 1.3rem; margin-top: 0.7rem; }
  .one { display: flex; align-items: center; gap: 0.7rem; padding: 0.8rem 0; border-top: 1px solid var(--line); overflow-wrap: anywhere; }
  .one:first-child { border-top: 0; }
  .off > .grow { opacity: 0.5; }
  b { font-weight: 600; }
  small { display: block; color: var(--dim); font-size: 0.88rem; }
  .out { color: var(--run); }
  summary { cursor: pointer; font-weight: 500; }
  .two { display: grid; grid-template-columns: 1fr 1fr; gap: 0.8rem; padding-top: 0.8rem; }
</style>
